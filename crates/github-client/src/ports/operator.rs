//! The operator's own credential (`Actor::Operator`): the token of the
//! login `gh` has on this machine, as a person's tools are signed in. It
//! comes back from `gh auth token` on stdout, never through a command line
//! (rule 5), is asked once for the life of the site, and is used as the
//! operator's alone: never minted, renewed or widened. The millwright's
//! verbs read as it (I4 slice 14, moved here from the millwright's `Gh`).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use tehas_ports::{Outcome, Secret};

/// How long `gh auth token` may take to answer.
pub(crate) const GH_BOUND: Duration = Duration::from_secs(30);

/// The stderr lines a failed `gh auth token` keeps. gh prints the cause
/// last, after any lines of context.
const CAUSE_LINES: usize = 3;

/// How often the wait looks to see whether `gh` has exited.
const POLL: Duration = Duration::from_millis(20);

/// Where the operator's token comes from: `program auth token`, within
/// `bound`, asked the first time a handle needs it and kept.
pub(crate) struct Operator {
    program: PathBuf,
    bound: Duration,
    got: OnceLock<Result<Secret, String>>,
}

impl Operator {
    /// The login of `program` (`gh`, or a test's stand-in), asked within
    /// `bound`.
    pub(crate) fn new(program: impl Into<PathBuf>, bound: Duration) -> Operator {
        Operator {
            program: program.into(),
            bound,
            got: OnceLock::new(),
        }
    }

    /// The operator's token. One `gh` cannot give is `SignedOut`: the
    /// operator signs in again. Why it could not is said once on stderr,
    /// with `gh`'s own last lines, which name no token.
    pub(crate) fn secret(&self) -> Result<Secret, Outcome> {
        self.got
            .get_or_init(|| {
                let got = ask_gh(&self.program, self.bound);
                if let Err(why) = &got {
                    eprintln!("github-client: the operator's credential: {why}");
                }
                got.map(Secret::new)
            })
            .clone()
            .map_err(|_| Outcome::SignedOut)
    }
}

/// The last `n` lines of `bytes` that are not blank, on one line.
fn last_lines(bytes: &[u8], n: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].join("; ")
}

/// The token `gh auth token` prints, or why there is none. A `gh` still
/// running at `bound` is killed and reaped.
fn ask_gh(program: &PathBuf, bound: Duration) -> Result<String, String> {
    let name = "gh auth";
    let mut child = Command::new(program)
        .args(["auth", "token"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{name}: {e}"))?;
    // Each pipe is read on a thread of its own, so a child that fills one
    // never waits on the other.
    let pipe = |r: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut out);
            }
            out
        })
    };
    let out = pipe(
        child
            .stdout
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
    );
    let err = pipe(
        child
            .stderr
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
    );
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() >= bound => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name}: no answer in {bound:?}"));
            }
            Ok(None) => thread::sleep(POLL),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{name}: {e}"));
            }
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if !status.success() {
        let status = match status.code() {
            Some(code) => format!("exit {code}"),
            None => "killed".to_owned(),
        };
        let cause = last_lines(&stderr, CAUSE_LINES);
        return Err(if cause.is_empty() {
            format!("{name}: {status}")
        } else {
            format!("{name}: {status}: {cause}")
        });
    }
    let token = String::from_utf8(stdout).map_err(|_| format!("{name}: not UTF-8"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err(format!("{name}: no token"));
    }
    Ok(token.to_owned())
}
