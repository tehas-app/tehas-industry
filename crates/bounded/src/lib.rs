//! The one rule of a bounded run, which two crates each kept a copy of
//! (tehas-industry#1872): start a program, wait for it to exit within a
//! bound, and end it and reap it at the bound, so a call that never returns
//! ends with a line to report instead of holding the pass open. These paths
//! are synchronous, so the wait is a poll on this thread and each pipe has
//! a thread of its own.
//!
//! [`run`] is the whole API. It owns two rules the copies had drifted on:
//!
//! - a child gets a process group of its own only when there is no
//!   terminal: with one, a group of its own would be a background job,
//!   stopped at its first read of the terminal and past the reach of the
//!   Ctrl-C the terminal sends its foreground group, so its bound then ends
//!   the child alone, or the group it made for itself ([`Kill::Group`]);
//! - only a child still running at the bound has its group killed: the
//!   child's pid names the group only until it is reaped, and after that
//!   it may name another group.
//!
//! Beside it stands [`program`], the command every program of the
//! workshop's serve is started by, bounded or not.
//! And [`missing_fence`], what a process's own status says of the fence a
//! program it starts runs under.

use std::cell::Cell;
use std::ffi::OsStr;
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

mod fence;

pub use fence::missing_fence;

/// A command that starts `program` with the real group of this process as
/// its only one of the three: real, effective and saved, whichever group this
/// process holds as its effective one. While the two are equal this changes
/// nothing. A tokio command is made of it with `From`.
pub fn program(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.gid(nix::unistd::getgid().as_raw());
    command
}

/// What a run keeps of the program's output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// Read both of its pipes here, and keep them, each up to this many
    /// bytes. An answer that is longer on either end is no answer: the
    /// command is ended there, nothing of it is given on, and the failure
    /// is [`too_long`]. A new read cannot leave the number out.
    Capture(usize),
    /// Keep nothing: the program's output goes on to our own stdout and
    /// stderr as it comes, as [`plain`] text, with [`SHOWN`] before each line.
    Stream,
    /// Show both as [`Out::Stream`] does, and keep the last non-empty line of
    /// its standard error for the failure: what it said last is the likeliest
    /// reason it did not finish.
    LastLine,
}

/// What a deadline kills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kill {
    /// The child alone, for a program that starts nothing that outlives it.
    /// It stays in this process's group, so an interrupt still reaches it.
    Child,
    /// The child and everything it started, for a script: when there is no
    /// terminal it runs in a process group of its own, and the whole group
    /// is killed at the bound; with a terminal the child stays in the
    /// caller's group and the bound ends it alone, unless it made itself
    /// the leader of a group: that one is ended whole.
    Group,
}

/// A program that exited within its bound.
#[derive(Debug)]
pub struct Ran {
    pub status: ExitStatus,
    /// Its standard output, with [`Out::Capture`]; empty otherwise.
    pub stdout: Vec<u8>,
    /// Its standard error, with [`Out::Capture`]; empty otherwise.
    pub stderr: Vec<u8>,
    /// The last non-empty line it printed on standard error, with
    /// [`Out::LastLine`]; None otherwise.
    pub last_line: Option<String>,
}

/// A program that did not start, could not be waited on, or outlived its
/// bound. What it printed before that is kept, with [`Out::Capture`].
#[derive(Debug)]
pub struct Fail {
    /// `<name>: ...`, ready to report. For a run that outlived its bound,
    /// the line [`no_answer`]; past the size kept, [`too_long`]; for an I/O
    /// error, that error as `name` says it.
    pub why: String,
    /// Whether the bound ended the run, so a caller can tell its two
    /// failures apart without reading `why`.
    pub timed_out: bool,
    /// The kind of the error that ended the run: [`io::ErrorKind::TimedOut`]
    /// for the bound, `FileTooLarge` past the size kept, the error's own kind
    /// for an error, `Other` for one
    /// this module made up. A caller whose port speaks [`io::Error`]
    /// rebuilds one from it.
    pub kind: io::ErrorKind,
    /// What it printed on standard output before that, with
    /// [`Out::Capture`]; empty otherwise.
    pub stdout: Vec<u8>,
    /// What it printed on standard error before that, with
    /// [`Out::Capture`]; empty otherwise.
    pub stderr: Vec<u8>,
    /// The last non-empty line of its standard error at the bound, with
    /// [`Out::LastLine`]; None otherwise, including when the reader gave no
    /// answer of its own. What it said last is the likeliest reason it did
    /// not finish.
    pub last_line: Option<String>,
}

/// How often the wait looks to see whether the child has exited.
const POLL: Duration = Duration::from_millis(20);

/// How long the readers of a child ended at its bound are given to see its
/// pipes close: something it started outside its group can hold them open.
const READER_GRACE: Duration = Duration::from_secs(1);

/// The line a call that outlived `bound` ends with.
pub fn no_answer(name: &str, bound: Duration) -> String {
    format!("{name}: no answer in {bound:?}")
}

/// The line a command ends with whose answer is longer than the `cap` bytes
/// that are kept of it.
pub fn too_long(name: &str, cap: usize) -> String {
    format!("{name}: its answer was longer than the {cap} bytes that are read of it")
}

/// `text` as a terminal may show it: each control character but the end of a
/// line and a tab is a space.
pub fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => ' ',
            c => c,
        })
        .collect()
}

/// `words`, which another program or a machine wrote, in quotes that they
/// cannot close: a person sees which words are not ours, and a search in
/// [`outside_quotes`] never meets them. What looks like a double quote is a
/// single one in them, and a backslash is doubled. What a terminal acts on,
/// turns around or hides is written as its escape, and so is a mark with no
/// letter or digit to stand on; letters, digits and signs of any script stay.
pub fn quoted(words: &str) -> String {
    let mut out = String::with_capacity(words.len() + 2);
    out.push('"');
    // Whether a mark can stand on what is written last: on our quote or on a
    // blank it could draw a quote of its own.
    let mut carries = false;
    for c in words.chars() {
        let mark = is_mark(c);
        let mut stands = false;
        if like_a_quote(c) {
            out.push('\'');
        } else if c == '\\' {
            out.push_str("\\\\");
        } else if hides(c) || mark && !carries {
            out.extend(c.escape_default());
        } else {
            out.push(c);
            stands = true;
        }
        carries = stands && (mark || c.is_alphanumeric());
    }
    out.push('"');
    out
}

/// A double quote, and the characters that a terminal shows like one.
fn like_a_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\u{2ba}'
            | '\u{2dd}'
            | '\u{2ee}'
            | '\u{2f5}'
            | '\u{2f6}'
            | '\u{5f4}'
            | '\u{1cd3}'
            | '\u{2018}'..='\u{201f}'
            | '\u{2032}'
            | '\u{2033}'
            | '\u{2034}'
            | '\u{2036}'
            | '\u{2037}'
            | '\u{2057}'
            | '\u{275d}'
            | '\u{275e}'
            | '\u{2760}'
            | '\u{2e42}'
            | '\u{3003}'
            | '\u{301d}'..='\u{301f}'
            | '\u{ff02}'
            | '\u{1f676}'..='\u{1f678}'
    )
}

/// Whether a terminal acts on `c`, turns the line around for it, or shows
/// nothing or nothing certain: a control or format character, the end of a line
/// or a paragraph, one of no meaning, and the letters and marks that are blank.
fn hides(c: char) -> bool {
    use unicode_general_category::GeneralCategory as Of;
    matches!(
        unicode_general_category::get_general_category(c),
        Of::Control
            | Of::Format
            | Of::LineSeparator
            | Of::ParagraphSeparator
            | Of::PrivateUse
            | Of::Surrogate
            | Of::Unassigned
    ) || matches!(
        c,
        '\u{34f}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{ffa0}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

fn is_mark(c: char) -> bool {
    use unicode_general_category::GeneralCategory as Of;
    matches!(
        unicode_general_category::get_general_category(c),
        Of::NonspacingMark | Of::SpacingMark | Of::EnclosingMark
    )
}

/// `words` as they are where they are one word, as a tag or a state is, and
/// [`quoted`] where they could read as a sentence of ours.
pub fn word(words: &str) -> String {
    let one = |b: u8| b.is_ascii_graphic() && b != b'"';
    if !words.is_empty() && words.bytes().all(one) {
        words.to_owned()
    } else {
        quoted(words)
    }
}

/// `text` cut to `most` characters. A quote that the cut leaves open is closed
/// within them, so what stands behind it later is outside.
pub fn cut(text: &str, most: usize) -> String {
    const CLOSED: &str = "...\"";
    let to = |n: usize| text.chars().take(n).collect::<String>();
    let all = to(most);
    if all.len() == text.len() || !ends_in_quotes(&all) {
        return all;
    }
    // The cut that leaves room for the end can stand before the quote.
    let short = to(most.saturating_sub(CLOSED.len()));
    if ends_in_quotes(&short) {
        short + CLOSED
    } else {
        short
    }
}

/// `text` with a NUL for each byte that stands in double quotes, the quotes
/// too: a place found in it is the same place in `text`. A quote behind a
/// backslash closes nothing, as in [`quoted`] and in `{:?}`. One that is never
/// closed reaches to the end.
pub fn outside_quotes(text: &str) -> String {
    masked(text).0
}

/// `text` with `to` for each `from` that stands outside its quotes.
pub fn replace_outside(text: &str, from: &str, to: &str) -> String {
    let mut out = text.to_owned();
    for (at, _) in outside_quotes(text).rmatch_indices(from) {
        out.replace_range(at..at + from.len(), to);
    }
    out
}

fn ends_in_quotes(text: &str) -> bool {
    masked(text).1
}

fn masked(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let (mut inside, mut escaped) = (false, false);
    for c in text.chars() {
        let quote = c == '"' && !escaped;
        if inside || quote {
            out.extend(std::iter::repeat_n('\0', c.len_utf8()));
        } else {
            out.push(c);
        }
        escaped = inside && c == '\\' && !escaped;
        inside ^= quote;
    }
    (out, inside)
}

/// Writes `text` on `terminal` at once. A terminal that is gone takes nothing
/// and ends nothing: what is told is no answer, and the work goes on.
pub fn tell(mut terminal: impl Write, text: &str) {
    let _ = terminal.write_all(text.as_bytes());
    let _ = terminal.flush();
}

/// `text` as one entry of a log: [`plain`], with every line after the first
/// set in, so that only an entry of our own begins at the start of a line.
pub fn entry(text: &str) -> String {
    plain(text.trim_end()).replace('\n', "\n    ")
}

/// Runs `command`, named `name` in what it reports, with `input` as its
/// stdin or none, and waits at most `bound` for it to exit and close its
/// output. Past the bound the child is killed and reaped, and its group too
/// while the child still leads one ([`Kill`]); the answer then is
/// [`no_answer`]. What the run keeps of the output follows `out`; [`Ran`]
/// and [`Fail`] name it.
///
/// A child that exits before it took all of its input breaks the pipe; its
/// exit status is then the answer. A broken write counts only when the child
/// says it succeeded.
pub fn run(
    name: &str,
    command: &mut Command,
    input: Option<&[u8]>,
    bound: Duration,
    kill: Kill,
    out: Out,
) -> Result<Ran, Fail> {
    run_while(name, command, input, bound, &|| None, kill, out)
}

/// [`run`] for a caller that may be told to end while the program runs:
/// `left` says how long is left then, None while nothing was told. It is asked
/// about once a second, and what it says ends the run when that is before
/// `bound`, as the bound does.
pub fn run_while(
    name: &str,
    command: &mut Command,
    input: Option<&[u8]>,
    bound: Duration,
    left: &dyn Fn() -> Option<Duration>,
    kill: Kill,
    out: Out,
) -> Result<Ran, Fail> {
    let grouped = kill == Kill::Group && !on_a_terminal();
    let limit = Limit::Whole(bound, left);
    run_grouped(name, command, input, limit, kill, out, grouped)
}

/// [`run`] with [`Out::Capture`] of `cap` bytes for a program that may take
/// as long as it likes while it prints: it is ended once nothing has come from
/// it, on either end, for `silence`. [`Fail`] keeps all that came before, and
/// [`Fail::timed_out`] tells the silence from the other failures.
pub fn run_until_silent(
    name: &str,
    command: &mut Command,
    silence: Duration,
    kill: Kill,
    cap: usize,
) -> Result<Ran, Fail> {
    let grouped = kill == Kill::Group && !on_a_terminal();
    let limit = Limit::Silence(silence);
    run_grouped(name, command, None, limit, kill, Out::Capture(cap), grouped)
}

/// The run behind [`run`], with the tty question answered instead of
/// asked: `grouped` says whether the child is to lead a group of its own,
/// which is the answer [`run`] reads from [`on_a_terminal`]. The tests of
/// the group rule drive it with the flag both ways, so they pin the rule
/// instead of the environment they happen to run in; one test checks that
/// [`run`] agrees with the probe. `grouped` is a group kill's to use: a
/// [`Kill::Child`] run never moves its child.
#[doc(hidden)]
pub fn run_with_group(
    name: &str,
    command: &mut Command,
    input: Option<&[u8]>,
    bound: Duration,
    kill: Kill,
    out: Out,
    grouped: bool,
) -> Result<Ran, Fail> {
    let limit = Limit::Whole(bound, &|| None);
    run_grouped(name, command, input, limit, kill, out, grouped)
}

/// What bounds a run.
enum Limit<'a> {
    /// The whole of it, and what may end it sooner ([`run_while`]).
    Whole(Duration, &'a dyn Fn() -> Option<Duration>),
    /// The time it may print nothing ([`run_until_silent`]).
    Silence(Duration),
}

/// A pipe that keeps when something last came on it.
struct Heard<R>(R, Arc<Mutex<Instant>>);

impl<R: Read> Read for Heard<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        if n > 0
            && let Ok(mut at) = self.1.lock()
        {
            *at = Instant::now();
        }
        Ok(n)
    }
}

/// When a run is ended: at its bound, or sooner when `left` says so meanwhile.
struct End<'a> {
    began: Instant,
    bound: Duration,
    /// How long after `began` it ends as `left` last said.
    sooner: Cell<Duration>,
    left: &'a dyn Fn() -> Option<Duration>,
    asked: Cell<Option<Instant>>,
    /// When something last came, for a run whose silence is bounded.
    heard: Option<Arc<Mutex<Instant>>>,
}

impl End<'_> {
    /// How often `left` is asked.
    const ASK: Duration = Duration::from_secs(1);

    fn at(&self) -> Instant {
        if let Some(heard) = &self.heard {
            let heard = heard.lock().map_or(self.began, |at| *at);
            return heard + self.bound;
        }
        let asked = self.asked.get();
        if asked.is_none_or(|at| at.elapsed() >= End::ASK) {
            self.asked.set(Some(Instant::now()));
            if let Some(left) = (self.left)() {
                let sooner = self.began.elapsed() + left;
                self.sooner.set(sooner.min(self.sooner.get()));
            }
        }
        self.began + self.sooner.get()
    }

    /// The time it had, as [`no_answer`] says it: in whole seconds where it is
    /// not the bound.
    fn had(&self) -> Duration {
        let had = self.sooner.get();
        if had < self.bound && had.as_secs() > 0 {
            Duration::from_secs(had.as_secs())
        } else {
            had
        }
    }
}

fn run_grouped(
    name: &str,
    command: &mut Command,
    input: Option<&[u8]>,
    limit: Limit<'_>,
    kill: Kill,
    out: Out,
    grouped: bool,
) -> Result<Ran, Fail> {
    let began = Instant::now();
    let last = Arc::new(Mutex::new(began));
    let (bound, left, heard) = match limit {
        Limit::Whole(bound, left) => (bound, left, None),
        Limit::Silence(silence) => (silence, &(|| None) as _, Some(Arc::clone(&last))),
    };
    let end = End {
        began,
        bound,
        sooner: Cell::new(bound),
        left,
        asked: Cell::new(None),
        heard,
    };
    let until = || end.at();
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let group = grouped && kill == Kill::Group;
    // A child can also have made itself the leader of one, as `timeout` does.
    let ends_group = |child: &Child| group || kill == Kill::Group && leads_a_group(child);
    if group {
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|e| failed(name, &e))?;
    // The writer owns the only end of the input, so the child sees its end
    // when the write is done.
    let mut wrote = match (child.stdin.take(), input) {
        (Some(mut pipe), Some(text)) => {
            let text = text.to_vec();
            Some(thread::spawn(move || pipe.write_all(&text)))
        }
        _ => None,
    };
    // Each pipe has a thread of its own, so this one is free to watch the
    // clock; killing the child closes the pipes, which ends the readers.
    // A reader that passed the cap says so here, and the watch loop ends
    // the child instead of waiting out the bound on a pipe that will keep
    // feeding it.
    let past_cap = Arc::new(AtomicBool::new(false));
    let mut captured = match out {
        Out::Capture(cap) => Some((
            reader(
                child.stdout.take().map(|p| Heard(p, Arc::clone(&last))),
                cap,
                Arc::clone(&past_cap),
            ),
            reader(
                child.stderr.take().map(|p| Heard(p, Arc::clone(&last))),
                cap,
                Arc::clone(&past_cap),
            ),
        )),
        Out::Stream | Out::LastLine => None,
    };
    let too_long = || match out {
        Out::Capture(cap) if past_cap.load(Ordering::Relaxed) => Some(Fail {
            why: too_long(name, cap),
            ..failed(name, &io::ErrorKind::FileTooLarge.into())
        }),
        _ => None,
    };
    // Dropped on every way out: what is said next starts a line of its own.
    let screen = OnScreen::default();
    let mut last_line = match out {
        Out::LastLine => Some(show(child.stderr.take(), Side::Err, &screen)),
        Out::Capture(_) | Out::Stream => None,
    };
    let mut shown = match out {
        Out::Stream => vec![
            Some(show(child.stdout.take(), Side::Out, &screen)),
            Some(show(child.stderr.take(), Side::Err, &screen)),
        ],
        Out::LastLine => vec![Some(show(child.stdout.take(), Side::Out, &screen))],
        Out::Capture(_) => Vec::new(),
    };
    let left = || until().saturating_duration_since(Instant::now());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            // Past the cap there is no answer to wait for: end the command
            // now, and give on nothing of what was read.
            Ok(None) if let Some(fail) = too_long() => {
                if ends_group(&child) {
                    end_group(&child);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail);
            }
            Ok(None) if !left().is_zero() => thread::sleep(POLL.min(left())),
            Ok(None) => {
                // At the bound the group is ended while the child still
                // leads it: children outliving the child is what the bound
                // must not leave behind. The readers are given a grace to
                // end, and what they kept is what the run reports.
                if ends_group(&child) {
                    end_group(&child);
                }
                let _ = child.kill();
                let _ = child.wait();
                // What it had printed is on our output before the caller
                // says that it was ended.
                let grace = Instant::now() + READER_GRACE;
                for lines in &mut shown {
                    let _ = finished_by(lines, || grace);
                }
                let (stdout, stderr, last_line) =
                    kept(&mut captured, &mut last_line, Instant::now() + READER_GRACE);
                return Err(Fail {
                    why: no_answer(name, end.had()),
                    timed_out: true,
                    kind: io::ErrorKind::TimedOut,
                    stdout,
                    stderr,
                    last_line,
                });
            }
            // A wait that cannot answer is not the bound: no group is
            // ended then, only the child is, as before groups were.
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let (stdout, stderr, last_line) =
                    kept(&mut captured, &mut last_line, Instant::now() + READER_GRACE);
                return Err(Fail {
                    stdout,
                    stderr,
                    last_line,
                    ..failed(name, &e)
                });
            }
        }
    };
    // The child is reaped by now, so its group is not killed any more: its
    // id may name another group. What it started can still hold its output
    // open: the readers have what is left of the bound, and past it the run
    // has no answer.
    // What was shown is no answer, so a program it left behind that holds the
    // output open is waited for a moment alone.
    for lines in &mut shown {
        let grace = Instant::now() + READER_GRACE;
        let _ = finished_by(lines, || until().min(grace));
    }
    match (&mut captured, &mut last_line) {
        (Some((o, e)), _) => {
            let ended = finished_by(&mut o.handle, until).is_some()
                && finished_by(&mut e.handle, until).is_some();
            if let Some(fail) = too_long() {
                return Err(fail);
            }
            if !ended {
                let (stdout, stderr) = (take(&o.bytes), take(&e.bytes));
                return Err(Fail {
                    why: no_answer(name, end.had()),
                    timed_out: true,
                    kind: io::ErrorKind::TimedOut,
                    stdout,
                    stderr,
                    last_line: None,
                });
            }
            let (stdout, stderr) = (take(&o.bytes), take(&e.bytes));
            for pipe in [&*o, &*e] {
                if let Some(e) = take_error(&pipe.error) {
                    return Err(Fail {
                        stdout,
                        stderr,
                        ..failed(name, &e)
                    });
                }
            }
            // A child that exits before taking all of its input breaks the
            // pipe, and its exit status is the answer to report. A broken
            // write counts only when the child says it succeeded.
            if let Some(e) = write_failed(wrote.take(), until, &status) {
                return Err(Fail {
                    stdout,
                    stderr,
                    ..failed(name, &e)
                });
            }
            Ok(Ran {
                status,
                stdout,
                stderr,
                last_line: None,
            })
        }
        (None, Some(_)) => {
            let last = match finished_by(&mut last_line, until) {
                Some(joined) => {
                    joined.unwrap_or_else(|_| Err(io::Error::other("the reader panicked")))
                }
                None => {
                    return Err(Fail {
                        why: no_answer(name, end.had()),
                        timed_out: true,
                        kind: io::ErrorKind::TimedOut,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        last_line: None,
                    });
                }
            };
            // What the reader itself could not say is said as it is, not as
            // `name` says it: it is the reader's own reading that failed.
            let last = last.map_err(|e| Fail {
                why: e.to_string(),
                timed_out: false,
                kind: e.kind(),
                stdout: Vec::new(),
                stderr: Vec::new(),
                last_line: None,
            })?;
            if let Some(e) = write_failed(wrote.take(), until, &status) {
                return Err(failed(name, &e));
            }
            Ok(Ran {
                status,
                stdout: Vec::new(),
                stderr: Vec::new(),
                last_line: last,
            })
        }
        (None, None) => {
            if let Some(e) = write_failed(wrote.take(), until, &status) {
                return Err(failed(name, &e));
            }
            Ok(Ran {
                status,
                stdout: Vec::new(),
                stderr: Vec::new(),
                last_line: None,
            })
        }
    }
}

/// What the input writer ended with, if its write failed and the child
/// claims it succeeded: a child that exits before taking all of its input
/// breaks the pipe, and its exit status is then the answer.
fn write_failed(
    wrote: Option<thread::JoinHandle<io::Result<()>>>,
    until: impl Fn() -> Instant,
    status: &ExitStatus,
) -> Option<io::Error> {
    if !status.success() {
        return None;
    }
    let wrote = wrote?;
    match finished_by(&mut Some(wrote), until) {
        Some(Ok(result)) => result.err(),
        Some(Err(_)) => Some(io::Error::other("the writer panicked")),
        None => Some(io::Error::other("the write did not end")),
    }
}

/// Whether this process has a terminal: a child opens `/dev/tty` for a host
/// key, a passphrase or a password, even with no standard input.
fn on_a_terminal() -> bool {
    std::fs::File::open("/dev/tty").is_ok()
}

/// Whether the child, not reaped yet, leads a process group.
fn leads_a_group(child: &Child) -> bool {
    i32::try_from(child.id()).is_ok_and(|id| {
        let id = nix::unistd::Pid::from_raw(id);
        nix::unistd::getpgid(Some(id)) == Ok(id)
    })
}

/// Kills the group the child leads: the child and everything it started.
/// The child still leads it, so it is not reaped: its pid names the group
/// until it is. bash's own `kill`, as a script needs bash anyway and a
/// `kill` program may not be there.
fn end_group(child: &Child) {
    let _ = program("bash")
        .args(["-c", "kill -KILL -- \"$1\"", "bash"])
        .arg(format!("-{}", child.id()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// A read pipe: the bytes so far, the error that ended the reading if one
/// did, and the thread that fills them.
struct Pipe {
    bytes: Arc<Mutex<Vec<u8>>>,
    error: Arc<Mutex<Option<io::Error>>>,
    handle: Option<thread::JoinHandle<()>>,
}

/// The reader of a capture: it keeps at most `cap` bytes plus one,
/// says so when the answer passed the cap, and stops reading. What keeps
/// coming after that is the child's own business, and its end belongs to
/// the watch loop.
fn reader<R: Read + Send + 'static>(pipe: Option<R>, cap: usize, past: Arc<AtomicBool>) -> Pipe {
    let bytes: Arc<Mutex<Vec<u8>>> = Arc::default();
    let error: Arc<Mutex<Option<io::Error>>> = Arc::default();
    let (b, e) = (Arc::clone(&bytes), Arc::clone(&error));
    let handle = thread::spawn(move || {
        let Some(mut pipe) = pipe else { return };
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    let passed = b
                        .lock()
                        .map(|mut b| {
                            let want = (cap + 1).saturating_sub(b.len());
                            b.extend_from_slice(&chunk[..n.min(want)]);
                            b.len() > cap
                        })
                        .unwrap_or(true);
                    if passed {
                        past.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                Err(x) if x.kind() == io::ErrorKind::Interrupted => {}
                Err(x) => {
                    if let Ok(mut e) = e.lock() {
                        *e = Some(x);
                    }
                    break;
                }
            }
        }
    });
    Pipe {
        bytes,
        error,
        handle: Some(handle),
    }
}

/// What the readers still hold after being given until `grace` to end:
/// the bytes and the last line a run that was ended here can report. The
/// readers of a killed child end on their own once its pipes close; one
/// that something the child started still holds open is left to end.
fn kept(
    captured: &mut Option<(Pipe, Pipe)>,
    last_line: &mut Option<thread::JoinHandle<io::Result<Option<String>>>>,
    grace: Instant,
) -> (Vec<u8>, Vec<u8>, Option<String>) {
    let (stdout, stderr) = match captured {
        Some((o, e)) => {
            let _ = finished_by(&mut o.handle, || grace);
            let _ = finished_by(&mut e.handle, || grace);
            (take(&o.bytes), take(&e.bytes))
        }
        None => (Vec::new(), Vec::new()),
    };
    let last = finished_by(last_line, || grace)
        .and_then(|joined| joined.ok())
        .and_then(|said| said.ok())
        .flatten();
    (stdout, stderr, last)
}

/// What the thread `h` returned, if it ends by `until`, asked again while it
/// runs; past that it is left to end on its own.
fn finished_by<T>(
    h: &mut Option<thread::JoinHandle<T>>,
    until: impl Fn() -> Instant,
) -> Option<thread::Result<T>> {
    let alive = h.as_ref()?;
    while !alive.is_finished() {
        if Instant::now() >= until() {
            return None;
        }
        thread::sleep(POLL);
    }
    let h = h.take()?;
    Some(h.join())
}

/// What a [`reader`] kept, taking it out of the buffer.
fn take(buffer: &Arc<Mutex<Vec<u8>>>) -> Vec<u8> {
    buffer
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default()
}

fn take_error(error: &Arc<Mutex<Option<io::Error>>>) -> Option<io::Error> {
    error.lock().ok().and_then(|mut e| e.take())
}

/// What stands before each line that a program shows as it runs, so that no
/// line of it reads as one of ours.
const SHOWN: &str = "  | ";

/// The most of one line that is held here; a longer one is shown as several.
const LINE_MAX: usize = 1024 * 1024;

/// How long the start of a line waits for the rest before a terminal shows
/// it: a question has no end of its line.
const UNENDED: Duration = Duration::from_millis(100);

/// The most characters of an unended line that are written again when more of
/// it comes; behind a longer one it goes on in a new line.
const AGAIN: usize = 72;

/// Our own end that a program's output is shown on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Out,
    Err,
}

impl Side {
    fn is_terminal(self) -> bool {
        match self {
            Side::Out => io::stdout().is_terminal(),
            Side::Err => io::stderr().is_terminal(),
        }
    }

    fn tell(self, text: &str) {
        match self {
            Side::Out => tell(io::stdout(), text),
            Side::Err => tell(io::stderr(), text),
        }
    }
}

/// What the two ends of one run have on the terminal.
#[derive(Default)]
struct Screen {
    /// The end whose line stands there with no end yet.
    unended: Mutex<Option<Side>>,
    /// The run is over: only whole lines are shown from now on, of a program
    /// it left behind.
    over: AtomicBool,
}

/// The [`Screen`] of a run; the run is over when this is dropped.
#[derive(Default)]
struct OnScreen(Arc<Screen>);

impl Drop for OnScreen {
    fn drop(&mut self) {
        self.0.over.store(true, Ordering::SeqCst);
        // A terminal that takes nothing holds a reader, not the run.
        let until = Instant::now() + READER_GRACE;
        while Instant::now() < until {
            let mut unended = match self.0.unended.try_lock() {
                Ok(it) => it,
                Err(TryLockError::Poisoned(it)) => it.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    thread::sleep(POLL);
                    continue;
                }
            };
            if let Some(side) = unended.take() {
                side.tell("\n");
            }
            return;
        }
    }
}

/// Why what is held of a line is written now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Now {
    /// Nothing more came for a while.
    Pause,
    /// A carriage return: what follows is drawn over it.
    Return,
    /// The end of the line, or of the output.
    End,
}

/// The line of a program that is being shown.
struct Line {
    side: Side,
    screen: Arc<Screen>,
    terminal: bool,
    /// What came of it and is not written yet, and since when.
    held: Vec<u8>,
    since: Option<Instant>,
    /// What stands on the terminal of it, with no end.
    stands: Option<String>,
    /// Whether what follows is drawn over what stands.
    back: bool,
}

impl Line {
    fn hold(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            self.held.extend_from_slice(bytes);
            self.since.get_or_insert_with(Instant::now);
        }
    }

    /// Writes what is held, each time from [`SHOWN`] on: where the terminal
    /// stands is not known, since a person's key or another program can have
    /// ended the line meanwhile. False when it stays held, as an unended line
    /// does where it is no terminal or the run is over.
    fn write(&mut self, now: Now) -> bool {
        self.since = None;
        // Held while it is written, so that the two ends take turns.
        let mut unended = self
            .screen
            .unended
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if now != Now::End && (!self.terminal || self.screen.over.load(Ordering::SeqCst)) {
            return false;
        }
        let rest = match now {
            Now::Pause => begun_letter(&self.held),
            Now::Return | Now::End => 0,
        };
        let rest = self.held.split_off(self.held.len() - rest);
        let held = std::mem::replace(&mut self.held, rest);
        let text = one_line(&String::from_utf8_lossy(&held));
        let on = if self.terminal { *unended } else { None };
        let mut out = String::new();
        if !text.is_empty() || now == Now::End && self.stands.is_none() {
            let stood = if self.back {
                None
            } else {
                self.stands.as_deref()
            };
            let stood = stood.unwrap_or_default();
            let again = stood.chars().count() + text.chars().count() <= AGAIN;
            let line = if again {
                format!("{stood}{text}")
            } else {
                text
            };
            if on.is_some_and(|side| side != self.side) || on.is_some() && !again && !self.back {
                out.push('\n');
            } else if self.stands.is_some() {
                out.push('\r');
            }
            out.push_str(SHOWN);
            out.push_str(&line);
            self.stands = Some(line);
            self.back = false;
            if self.terminal {
                *unended = Some(self.side);
            }
        }
        if now == Now::End {
            // Another line can have ended it already.
            if !self.terminal || *unended == Some(self.side) {
                out.push('\n');
            }
            if *unended == Some(self.side) {
                *unended = None;
            }
            self.stands = None;
            self.back = false;
        }
        if !out.is_empty() {
            self.side.tell(&out);
        }
        true
    }
}

/// How many bytes at the end of `bytes` are the start of a letter.
fn begun_letter(bytes: &[u8]) -> usize {
    let last = bytes.utf8_chunks().last();
    last.map_or(0, |c| c.invalid().len())
}

/// `text` as [`plain`] has it, on one line that no terminal breaks or turns
/// around.
fn one_line(text: &str) -> String {
    plain(text)
        .chars()
        .map(|c| match c {
            '\n'
            | '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => ' ',
            c => c,
        })
        .collect()
}

/// Whether `pipe` has something to read, or its end, before `until`.
fn comes(pipe: &impl AsFd, until: Instant) -> bool {
    use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let left = PollTimeout::try_from(left).unwrap_or(PollTimeout::MAX);
        match poll(&mut [PollFd::new(pipe.as_fd(), PollFlags::POLLIN)], left) {
            Ok(0) => return false,
            Err(nix::errno::Errno::EINTR) => {}
            // The read says what is wrong.
            Ok(_) | Err(_) => return true,
        }
    }
}

/// Shows what comes on `pipe` on our own `side`, as [`plain`] text with
/// [`SHOWN`] before each line, and keeps the last non-empty line, as a run that
/// keeps its last line has it: None when it said nothing worth saying, since an
/// empty line is not a line the run would report. A terminal shows an unended
/// line after [`UNENDED`], and a carriage return draws over the line; anything
/// else is given whole lines, a carriage return a space in them. A terminal
/// that is gone ends nothing: the pipe is read to its end.
fn show<R: Read + AsFd + Send + 'static>(
    pipe: Option<R>,
    side: Side,
    screen: &OnScreen,
) -> thread::JoinHandle<io::Result<Option<String>>> {
    let mut line = Line {
        side,
        screen: Arc::clone(&screen.0),
        terminal: side.is_terminal(),
        held: Vec::new(),
        since: None,
        stands: None,
        back: false,
    };
    thread::spawn(move || {
        let mut last: Option<String> = None;
        let Some(mut pipe) = pipe else {
            return Ok(last);
        };
        // The whole line as it came, for the last one.
        let mut said = Vec::new();
        let mut keep = |said: &mut Vec<u8>| {
            let text = first_line(said);
            if !text.is_empty() {
                last = Some(text);
            }
            said.clear();
        };
        let mut chunk = [0u8; 8192];
        let ended = loop {
            if let Some(since) = line.since
                && !comes(&pipe, since + UNENDED)
            {
                line.write(Now::Pause);
                continue;
            }
            let read = match pipe.read(&mut chunk) {
                Ok(0) => break Ok(()),
                Ok(n) => &chunk[..n],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => break Err(e),
            };
            for piece in read.split_inclusive(|b| matches!(b, b'\n' | b'\r')) {
                said.extend_from_slice(piece);
                match piece.split_last() {
                    Some((b'\n', text)) => {
                        line.hold(text);
                        line.write(Now::End);
                        keep(&mut said);
                    }
                    Some((b'\r', text)) => {
                        line.hold(text);
                        if line.write(Now::Return) {
                            line.back = true;
                        } else {
                            line.hold(b"\r");
                        }
                    }
                    _ => line.hold(piece),
                }
                if said.len() >= LINE_MAX {
                    // The start of a letter goes with the next piece.
                    let rest = line
                        .held
                        .split_off(line.held.len() - begun_letter(&line.held));
                    line.write(Now::End);
                    line.hold(&rest);
                    said.truncate(said.len() - rest.len());
                    keep(&mut said);
                    said.extend_from_slice(&rest);
                }
            }
        };
        if !said.is_empty() {
            line.write(Now::End);
            keep(&mut said);
        }
        ended.map(|()| last)
    })
}

/// The first non-blank line of bytes, trimmed: what one line of a
/// program's error reads as. The reader keeps the last such line; a line
/// that trims to nothing is not what the run would say.
fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim().to_owned())
        .unwrap_or_default()
}

/// The failure of a program `name` could not be run or waited on.
fn failed(name: &str, e: &io::Error) -> Fail {
    Fail {
        why: format!("{name}: {e}"),
        timed_out: false,
        kind: e.kind(),
        stdout: Vec::new(),
        stderr: Vec::new(),
        last_line: None,
    }
}
