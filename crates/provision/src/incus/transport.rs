//! How a line reaches Incus. `Local` is this host, the binaries' transport.
//! `OverRunner` calls the `create::Runner` method each caller called before
//! the port, so a test's runner that answers command lines answers the
//! adapter's (IND-G1, R10). `Replay` answers from recorded samples, for the
//! contract tests.

use std::io;
use std::time::Duration;

use super::argv::Line;
use super::factory::Output;
use crate::create::{ASK_BOUND, Runner, System};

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

#[cfg(feature = "fakes")]
pub use replay::{Replay, Sample};

#[cfg(feature = "fakes")]
mod replay {
    use std::collections::{BTreeMap, VecDeque};
    use std::io;
    use std::sync::Mutex;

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
            let (stdout, stderr) = match how {
                How::RunWithin(_) => (Vec::new(), String::new()),
                How::RunLastErrorWithin(_) => (Vec::new(), s.stderr),
                _ => (s.stdout.into_bytes(), s.stderr),
            };
            Ok(Output {
                status: s.status,
                stdout,
                stderr,
                stderr_bytes: 0,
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
        assert_eq!(e.to_string(), "sh: no answer in 500ms: building");
        assert!(began.elapsed() < Duration::from_secs(4));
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
