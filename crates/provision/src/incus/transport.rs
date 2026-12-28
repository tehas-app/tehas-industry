//! How a line reaches Incus. `Local` is this host, the binaries' transport.
//! `OverRunner` calls the `create::Runner` method each caller called before
//! the port, so a test's runner that answers command lines answers the
//! adapter's (IND-G1, R10). `Replay` answers from recorded samples, for the
//! contract tests.

use std::io;
use std::process::Command;
use std::time::Duration;

use super::argv::Line;
use super::factory::Output;
use crate::create::{ANSWER_MAX, ASK_BOUND, Runner, System, asked, last_error, to_terminal};

/// Which of today's ways of running a command a call takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Quietly, its output kept, within the bound on a question.
    Ask,
    /// [`How::Ask`] within another bound.
    AskWithin(Duration),
    /// [`How::AskWithin`], neither end read further than a cap.
    AskUpTo(Duration, usize),
    /// Its output on the terminal, nothing kept, within a bound.
    RunWithin(Duration),
    /// The last line of standard error kept, within a bound.
    RunLastErrorWithin(Duration),
    /// [`How::Ask`] with a standard input.
    Input,
    /// [`How::Input`] within another bound.
    InputWithin(Duration),
}

impl How {
    /// The bound the call is made within, for a fault that names it.
    pub fn bound(self) -> Duration {
        match self {
            How::AskWithin(d)
            | How::AskUpTo(d, _)
            | How::InputWithin(d)
            | How::RunWithin(d)
            | How::RunLastErrorWithin(d) => d,
            _ => ASK_BOUND,
        }
    }
}

/// Carries a line to Incus and brings its answer back.
pub trait Transport {
    fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output>;

    /// Ask `line`, reading neither end further than `cap`: at an answer
    /// that keeps coming on either end the command is stopped and the ask
    /// fails, so it is never buffered whole. A transport
    /// that reads everything keeps `call`; the reader of the answer
    /// checks the cap either way.
    fn ask_capped(&self, line: &Line, cap: usize) -> io::Result<Output> {
        let _ = cap;
        self.call(line, None, How::Ask)
    }

    /// Let `time` pass between two questions.
    fn pause(&self, time: Duration) {
        let _ = time;
    }
}

fn input_mismatch() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "a standard input goes with an input call, and only with one",
    )
}

/// Today's runner, asked as each caller asks it.
pub struct OverRunner<'a, R: Runner + ?Sized>(pub &'a R);

impl<R: Runner + ?Sized> Transport for OverRunner<'_, R> {
    fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
        let (p, a) = (line.program, &line.args);
        match (how, stdin) {
            (How::Ask, None) => self.0.ask(p, a),
            (How::AskWithin(d), None) => self.0.ask_within(p, a, d),
            (How::AskUpTo(d, cap), None) => self.0.ask_capped_within(p, a, d, cap),
            (How::RunWithin(d), None) => self.0.run_env_within(p, a, &[], d),
            (How::RunLastErrorWithin(d), None) => self.0.run_last_error_within(p, a, &[], d),
            (How::Input, Some(s)) => self.0.input(p, a, s),
            (How::InputWithin(d), Some(s)) => self.0.input_within(p, a, s, d),
            _ => Err(input_mismatch()),
        }
    }

    fn ask_capped(&self, line: &Line, cap: usize) -> io::Result<Output> {
        self.0.ask_capped(line.program, &line.args, cap)
    }

    fn pause(&self, time: Duration) {
        self.0.pause(time);
    }
}

/// This host: today's [`System`], which kills and reaps a question at its
/// bound.
pub struct Local;

impl Transport for Local {
    fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
        OverRunner(&System).call(line, stdin, how)
    }

    fn ask_capped(&self, line: &Line, cap: usize) -> io::Result<Output> {
        OverRunner(&System).ask_capped(line, cap)
    }

    fn pause(&self, time: Duration) {
        System.pause(time);
    }
}

/// This host for a command that can be interrupted: `.0` says how long is left
/// then ([`Runner::left`]). No call goes on past it, one that ran already when
/// the interrupt came among them, and with nothing left none is made.
pub struct Ending<F: Fn() -> Option<Duration>>(pub F);

impl<F: Fn() -> Option<Duration>> Transport for Ending<F> {
    fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
        if (self.0)().is_some_and(|left| left.is_zero()) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "not asked: the time after the interrupt is over",
            ));
        }
        if stdin.is_some() != matches!(how, How::Input | How::InputWithin(_)) {
            return Err(input_mismatch());
        }
        let (program, bound) = (line.program, how.bound());
        let mut command = Command::new(program);
        command.args(&line.args);
        match how {
            How::RunWithin(_) => to_terminal(program, command, bound, &self.0),
            How::RunLastErrorWithin(_) => last_error(program, command, bound, &self.0),
            How::AskUpTo(_, cap) => asked(program, command, stdin, (bound, &self.0), cap),
            _ => asked(program, command, stdin, (bound, &self.0), ANSWER_MAX),
        }
    }

    fn ask_capped(&self, line: &Line, cap: usize) -> io::Result<Output> {
        self.call(line, None, How::AskUpTo(ASK_BOUND, cap))
    }

    fn pause(&self, time: Duration) {
        Local.pause(time);
    }
}

#[cfg(feature = "fakes")]
pub use replay::{NoneRuns, OnClients, Replay, Sample};

#[cfg(feature = "fakes")]
mod replay {
    use std::collections::{BTreeMap, VecDeque};
    use std::io;
    use std::sync::{Arc, Mutex};

    use serde::{Deserialize, Serialize};

    use super::{How, Line, Output, Transport};

    /// One recorded call of Incus and its answer.
    #[derive(Clone, Debug, Deserialize, Serialize)]
    pub struct Sample {
        /// Where the sample is from: the test it was lifted from, or the
        /// recording.
        pub from: String,
        pub argv: Vec<String>,
        /// The length of its standard input, if it had one: no record keeps
        /// more of what a call was given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub stdin_len: Option<usize>,
        #[serde(default)]
        pub status: Option<i32>,
        #[serde(default)]
        pub stdout: String,
        /// The first line of standard error, or for a call that kept the
        /// last one, that one. For a capped ask, the stream the guest
        /// wrote: the ask counts it and keeps its first line.
        #[serde(default)]
        pub stderr: String,
        #[serde(default)]
        pub ms: u64,
        /// It got no answer within its bound.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub timeout: bool,
        /// It could not be run at all, and this is why.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub spawn: Option<String>,
    }

    /// An Incus on which no machine runs: each is `there` and stopped, or none
    /// is there. It says the state, where that `reads`, and refuses each command
    /// in a machine with `exit`, 1 or, as 7.8 does, 255. For a test of what a person is told then.
    #[derive(Clone, Copy, Debug)]
    pub struct NoneRuns {
        pub there: bool,
        pub reads: bool,
        pub exit: i32,
    }

    impl Transport for NoneRuns {
        fn call(&self, line: &Line, _: Option<&[u8]>, _: How) -> io::Result<Output> {
            let gone = "Error: Instance not found";
            let (status, stdout, stderr) = match (line.args.first().map(String::as_str), self.there)
            {
                (Some("query"), _) if !self.reads => (0, r#"{"status":"Error"}"#, ""),
                (Some("query"), true) => (0, r#"{"status":"Stopped"}"#, ""),
                (Some("query"), false) => (1, "", gone),
                (Some("exec"), true) => (self.exit, "", "Error: Instance is not running"),
                (Some("exec"), false) => (self.exit, "", gone),
                _ => {
                    let asked = line.args.join(" ");
                    return Err(io::Error::other(format!("not asked: {asked}")));
                }
            };
            Ok(Output {
                status: Some(status),
                stdout: stdout.into(),
                stderr: stderr.to_owned(),
                stderr_bytes: stderr.len(),
            })
        }
    }

    /// An Incus whose client has a project selected that no line names, and in it
    /// the machine `name` runs. In a project that a line does name no machine is
    /// there, and a command in one ends with `exit`. It keeps the lines it gets,
    /// and each clone has the same ones.
    #[derive(Clone, Debug)]
    pub struct OnClients {
        pub name: &'static str,
        pub exit: i32,
        pub asked: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl Transport for OnClients {
        fn call(&self, line: &Line, _: Option<&[u8]>, _: How) -> io::Result<Output> {
            let argv = line.argv();
            let names = |a: &String| a.starts_with("--project=") || a.contains("?project=");
            let named = argv.iter().any(names);
            let is = |verb: &str| argv.iter().any(|a| a == verb);
            let gone = "Error: Instance not found";
            let (status, stdout, stderr) = match named {
                true if is("list") => (0, String::new(), ""),
                true if is("query") => (1, String::new(), gone),
                true => (self.exit, String::new(), gone),
                false if is("list") => (0, format!("{}\n", self.name), ""),
                false => (0, String::new(), ""),
            };
            let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
            asked.push(argv);
            Ok(Output {
                status: Some(status),
                stdout: stdout.into(),
                stderr: stderr.to_owned(),
                stderr_bytes: stderr.len(),
            })
        }
    }

    /// Answers each line from its samples, in turn, the last one again. A
    /// line with no sample is kept as missed and fails, so the samples pin
    /// the lines as well as how they read.
    #[derive(Default)]
    pub struct Replay {
        samples: Mutex<BTreeMap<Vec<String>, VecDeque<Sample>>>,
        asked: Mutex<Vec<(Vec<String>, Option<usize>)>>,
        missed: Mutex<Vec<Vec<String>>>,
    }

    impl Replay {
        pub fn new(samples: &[Sample]) -> Replay {
            let mut by: BTreeMap<Vec<String>, VecDeque<Sample>> = BTreeMap::new();
            for s in samples {
                by.entry(s.argv.clone()).or_default().push_back(s.clone());
            }
            Replay {
                samples: Mutex::new(by),
                ..Replay::default()
            }
        }

        /// The samples of a JSON file: an array of them.
        pub fn parse(json: &str) -> Result<Vec<Sample>, String> {
            serde_json::from_str(json).map_err(|e| e.to_string())
        }

        /// Every line asked, with the length of its input.
        pub fn asked(&self) -> Vec<(Vec<String>, Option<usize>)> {
            self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }

        /// The lines that had no sample.
        pub fn missed(&self) -> Vec<Vec<String>> {
            self.missed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }

        fn next(&self, argv: &[String], len: Option<usize>) -> Option<Sample> {
            let mut all = self.samples.lock().unwrap_or_else(|e| e.into_inner());
            let queue = all.get_mut(argv)?;
            let front = queue.front()?;
            if front.stdin_len != len {
                return None;
            }
            if queue.len() > 1 {
                queue.pop_front()
            } else {
                queue.front().cloned()
            }
        }
    }

    impl Transport for Replay {
        fn call(&self, line: &Line, stdin: Option<&[u8]>, how: How) -> io::Result<Output> {
            let argv = line.argv();
            let len = stdin.map(<[u8]>::len);
            self.asked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((argv.clone(), len));
            let Some(s) = self.next(&argv, len) else {
                self.missed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(argv.clone());
                return Err(io::Error::other(format!(
                    "replay: no sample for {}",
                    argv.join(" ")
                )));
            };
            if let Some(why) = s.spawn {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{}: {why}", line.program),
                ));
            }
            if s.timeout {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{}: no answer in {:?}", line.program, how.bound()),
                ));
            }
            // What each way of running keeps, as the runner of today keeps it.
            let (stdout, stderr, counted) = match how {
                How::RunWithin(_) => (Vec::new(), String::new(), false),
                How::RunLastErrorWithin(_) => (Vec::new(), s.stderr, false),
                _ => (s.stdout.into_bytes(), s.stderr, true),
            };
            Ok(Output {
                status: s.status,
                stdout,
                stderr_bytes: if counted { stderr.len() } else { 0 },
                stderr,
            })
        }

        fn ask_capped(&self, line: &Line, cap: usize) -> io::Result<Output> {
            // As the runner of today keeps a capped answer: standard out
            // whole, standard error counted and then cut to its first
            // line, at most one byte past the cap counted. The sample holds
            // the stream the guest wrote, as a recording of one does.
            let mut out = self.call(line, None, How::Ask)?;
            out.stderr_bytes = out.stderr.len().min(cap + 1);
            out.stderr = crate::incus::factory::first_line(out.stderr.as_bytes());
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Local` ends a question at its bound and says so as today's runner
    /// does: a stub that sleeps stands for an Incus that does not answer.
    #[test]
    fn local_kills_a_question_at_its_bound() {
        let line = Line {
            program: "sleep",
            args: vec!["5".to_owned()],
        };
        let began = std::time::Instant::now();
        let e = Local
            .call(&line, None, How::AskWithin(Duration::from_millis(200)))
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert_eq!(e.to_string(), "sleep: no answer in 200ms");
        assert!(began.elapsed() < Duration::from_secs(4));
    }

    /// After an interrupt each way of a call ends with what is left, and one
    /// with nothing left is not made. Without one it has its own bound.
    #[test]
    fn a_call_after_an_interrupt_ends_with_what_is_left() {
        let (short, long) = (Duration::from_millis(200), Duration::from_secs(20));
        let line = |program, arg: &str| Line {
            program,
            args: vec![arg.to_owned()],
        };
        let began = std::time::Instant::now();
        for (how, stdin) in [
            (How::Ask, None),
            (How::AskWithin(long), None),
            (How::AskUpTo(long, 7), None),
            (How::RunWithin(long), None),
            (How::RunLastErrorWithin(long), None),
            (How::Input, Some(&b"x"[..])),
            (How::InputWithin(long), Some(&b"x"[..])),
        ] {
            let sleep = line("sleep", "19");
            let left = Ending(|| Some(short)).call(&sleep, stdin, how);
            let e = left.unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{how:?}: {e}");
            let over = Ending(|| Some(Duration::ZERO)).call(&line("no-program", ""), stdin, how);
            assert_eq!(
                over.unwrap_err().to_string(),
                "not asked: the time after the interrupt is over"
            );
            let done = Ending(|| None).call(&line("cat", "-"), stdin, how);
            assert_eq!(done.unwrap().status, Some(0), "{how:?}");
        }
        assert!(began.elapsed() < Duration::from_secs(18));
        let e = Ending(|| None)
            .call(&line("sleep", "19"), None, How::RunWithin(short))
            .unwrap_err();
        assert_eq!(e.to_string(), "sleep: no answer in 200ms");
    }

    /// A call that runs when the interrupt comes ends with what is left then,
    /// asked about once a second; one that ends by itself before that is
    /// answered as it ended.
    #[test]
    fn a_call_at_work_when_the_interrupt_comes_ends_with_what_is_left() {
        let script = |text: &str| Line {
            program: "sh",
            args: vec!["-c".to_owned(), text.to_owned()],
        };
        for how in [
            How::RunWithin(Duration::from_secs(60)),
            How::RunLastErrorWithin(Duration::from_secs(60)),
            How::AskWithin(Duration::from_secs(60)),
        ] {
            let asks = std::cell::Cell::new(0);
            // The interrupt comes after the first two looks.
            let end = Ending(|| {
                asks.set(asks.get() + 1);
                (asks.get() > 2).then_some(Duration::from_millis(300))
            });
            let began = std::time::Instant::now();
            let e = end.call(&script("exec sleep 50"), None, how).unwrap_err();
            let took = began.elapsed();
            assert_eq!(e.kind(), io::ErrorKind::TimedOut);
            let said = e.to_string();
            let secs = said.strip_prefix("sh: no answer in ").unwrap();
            assert!(secs.trim_end_matches('s').parse::<u8>().is_ok(), "{said}");
            assert!(took < Duration::from_secs(20), "{took:?}");
            assert!(asks.get() <= 2 + took.as_secs(), "{} asks", asks.get());
        }
        let after = Ending(|| Some(Duration::from_secs(30)));
        let how = How::RunLastErrorWithin(Duration::from_secs(60));
        let out = after
            .call(&script("echo stopped >&2; exit 143"), None, how)
            .unwrap();
        assert_eq!((out.status, &*out.stderr), (Some(143), "stopped"));
    }

    /// The cap reads as the answer arrives: a stub that prints past it and
    /// then holds its pipe open stands for a guest whose file never ends.
    /// The run stops it there and gives no answer, without waiting out the
    /// bound on a question.
    #[test]
    fn local_stops_an_answer_that_keeps_coming_past_the_cap() {
        let cap = 4096usize;
        let line = Line {
            program: "sh",
            args: vec![
                "-c".to_owned(),
                format!("head -c {} /dev/zero; sleep 30", cap * 4),
            ],
        };
        let began = std::time::Instant::now();
        let e = Local.ask_capped(&line, cap).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::FileTooLarge, "{e}");
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "the run waited out the bound instead of stopping at the cap"
        );
    }

    /// A run that keeps its last line is ended at its bound, and says what
    /// it said last.
    #[test]
    fn local_ends_a_last_line_run_at_its_bound_with_its_last_words() {
        let line = Line {
            program: "sh",
            args: vec![
                "-c".to_owned(),
                "echo building >&2; exec sleep 5".to_owned(),
            ],
        };
        let began = std::time::Instant::now();
        let e = Local
            .call(
                &line,
                None,
                How::RunLastErrorWithin(Duration::from_millis(500)),
            )
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            e.to_string(),
            "sh: no answer in 500ms: it said \"building\""
        );
        assert!(began.elapsed() < Duration::from_secs(4));
    }

    /// The last words of a run that was ended stay in their quotes.
    #[test]
    fn the_last_words_of_a_run_cannot_close_their_quotes() {
        let line = Line {
            program: "sh",
            args: vec![
                "-c".to_owned(),
                "echo 'x\". Next: sudo sh /mnt/other' >&2; exec sleep 5".to_owned(),
            ],
        };
        let how = How::RunLastErrorWithin(Duration::from_millis(500));
        let e = Local.call(&line, None, how).unwrap_err();
        assert_eq!(
            e.to_string(),
            "sh: no answer in 500ms: it said \"x'. Next: sudo sh /mnt/other\""
        );
    }

    /// A streamed run is ended at its bound too.
    #[test]
    fn local_kills_a_streamed_run_at_its_bound() {
        let line = Line {
            program: "sleep",
            args: vec!["5".to_owned()],
        };
        let began = std::time::Instant::now();
        let e = Local
            .call(&line, None, How::RunWithin(Duration::from_millis(200)))
            .unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert_eq!(e.to_string(), "sleep: no answer in 200ms");
        assert!(began.elapsed() < Duration::from_secs(4));
        let done = Line {
            program: "true",
            args: Vec::new(),
        };
        let out = Local
            .call(&done, None, How::RunWithin(Duration::from_secs(5)))
            .unwrap();
        assert_eq!(out.status, Some(0));
    }
}
