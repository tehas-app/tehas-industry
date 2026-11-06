//! Every program millwright starts runs through [`run`]: with a deadline, so
//! a call that never returns ends with a line to report instead of holding
//! the pass open. A child still running at the deadline is killed and
//! reaped. These paths are synchronous, so the wait is a poll on this thread
//! and each pipe has a thread of its own.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// What a deadline kills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kill {
    /// The child alone, for a program that starts nothing that outlives it.
    /// It stays in this process's group, so an interrupt still reaches it.
    Child,
    /// The child and everything it started, for a script: it runs in a
    /// process group of its own, and the whole group is killed.
    Group,
}

/// A program that exited within its bound.
#[derive(Debug)]
pub struct Ran {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// A program that did not start, could not be waited on, or outlived its
/// bound. What it printed before that is kept.
#[derive(Debug)]
pub struct Fail {
    /// `<program> <verb>: ...`, ready to report.
    pub why: String,
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// How often the wait looks to see whether the child has exited.
const POLL: Duration = Duration::from_millis(20);

/// The line a call that outlived `bound` ends with.
pub fn no_answer(name: &str, bound: Duration) -> String {
    format!("{name}: no answer in {bound:?}")
}

type Buffer = Arc<Mutex<Vec<u8>>>;

/// Runs `command`, named `name` (`<program> <verb>`) in what it reports, with
/// `input` as its stdin or none, and waits at most `bound` for it to exit and
/// close its output. Past the bound the child, or its group, is killed and
/// reaped, and the answer is [`no_answer`].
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
) -> Result<Ran, Fail> {
    let began = Instant::now();
    if kill == Kill::Group {
        command.process_group(0);
    }
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| failed(name, &e))?;
    // Each reader holds a sender and drops it when its pipe closes, so the
    // receiver is disconnected once both are done.
    let (open, closed) = mpsc::channel::<()>();
    let out = reader(child.stdout.take(), open.clone());
    let err = reader(child.stderr.take(), open);
    let wrote = match (child.stdin.take(), input) {
        (Some(mut pipe), Some(text)) => {
            let text = text.to_vec();
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || {
                let _ = tx.send(pipe.write_all(&text));
            });
            Some(rx)
        }
        _ => None,
    };
    let left = || bound.saturating_sub(began.elapsed());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if !left().is_zero() => thread::sleep(POLL.min(left())),
            Ok(None) => return Err(end(&mut child, kill, no_answer(name, bound), &out, &err)),
            Err(e) => {
                let why = failed(name, &e).why;
                return Err(Fail {
                    timed_out: false,
                    ..end(&mut child, kill, why, &out, &err)
                });
            }
        }
    };
    // Something the child started can still hold its output open.
    match closed.recv_timeout(left()) {
        Err(mpsc::RecvTimeoutError::Disconnected) => {}
        _ => return Err(end(&mut child, kill, no_answer(name, bound), &out, &err)),
    }
    let (stdout, stderr) = (take(&out.0), take(&err.0));
    for e in [&out.1, &err.1] {
        if let Some(e) = e.lock().map(|mut e| e.take()).unwrap_or(None) {
            return Err(Fail {
                stdout,
                stderr,
                ..failed(name, &e)
            });
        }
    }
    if let Some(Ok(Err(e))) = wrote.map(|rx| rx.try_recv())
        && status.success()
    {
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
    })
}

fn failed(name: &str, e: &io::Error) -> Fail {
    Fail {
        why: format!("{name}: {e}"),
        timed_out: false,
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

type Pipe = (Buffer, Arc<Mutex<Option<io::Error>>>);

fn reader<R: Read + Send + 'static>(pipe: Option<R>, open: mpsc::Sender<()>) -> Pipe {
    let bytes: Buffer = Arc::default();
    let error: Arc<Mutex<Option<io::Error>>> = Arc::default();
    let (b, e) = (Arc::clone(&bytes), Arc::clone(&error));
    thread::spawn(move || {
        let _open = open;
        let Some(mut pipe) = pipe else { return };
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => b
                    .lock()
                    .map(|mut b| b.extend_from_slice(&chunk[..n]))
                    .unwrap_or(()),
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
    (bytes, error)
}

fn take(buffer: &Buffer) -> Vec<u8> {
    buffer.lock().map(|b| b.clone()).unwrap_or_default()
}

/// Kills and reaps the child, and its group when it has one, and keeps what
/// it printed so far. The reader threads end when the last holder of the
/// pipes is gone; they are not waited for.
fn end(child: &mut Child, kill: Kill, why: String, out: &Pipe, err: &Pipe) -> Fail {
    if kill == Kill::Group {
        // The child leads its group, so its pid names the group, and the pid
        // is not reused while the group has members. bash's own `kill`, as a
        // script needs bash anyway and a `kill` program may not be there.
        let _ = Command::new("bash")
            .args(["-c", "kill -KILL -- \"$1\"", "bash"])
            .arg(format!("-{}", child.id()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
    Fail {
        why,
        timed_out: true,
        stdout: take(&out.0),
        stderr: take(&err.0),
    }
}
