//! [`bounded::Out::LastLine`]: the streamed run that keeps the last line
//! of standard error for the failure.

use std::time::{Duration, Instant};

use bounded::{Kill, Out, no_answer, run};

use super::support;

/// What a run that keeps its last line reports: the status, nothing
/// captured, and the last non-blank line trimmed.
#[test]
fn a_run_that_keeps_its_last_line_reports_the_last_said_line() {
    let d = support::dir("last");
    let mut c = d.script("run", "printf 'one\\n\\n   two   \\n' >&2; exit 4");
    let ran = run(
        "step",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        Out::LastLine,
    )
    .expect("it exits");
    assert_eq!(ran.status.code(), Some(4));
    assert_eq!(ran.last_line.as_deref(), Some("two"));
    assert!(ran.stdout.is_empty() && ran.stderr.is_empty());
}

/// The failure of a run that outlived its bound names what it said last:
/// that line is the likeliest reason it did not finish. The words are
/// `no_answer`, and the caller may add the line to them.
#[test]
fn a_last_line_run_ended_at_its_bound_says_its_last_words() {
    let d = support::dir("late");
    let mut c = d.script("run", "echo building >&2; sleep 30");
    // A second of bound, not the short one: the line has to reach the pipe
    // before the bound ends the child, and a loaded machine takes longer to
    // start a shell. The bound is still what ends the run.
    let began = Instant::now();
    let e = run(
        "sh",
        &mut c,
        None,
        Duration::from_secs(1),
        Kill::Group,
        Out::LastLine,
    )
    .expect_err("the sleep outlives its bound");
    assert!(e.timed_out);
    assert_eq!(e.kind, std::io::ErrorKind::TimedOut);
    assert_eq!(e.why, no_answer("sh", Duration::from_secs(1)));
    assert_eq!(e.last_line.as_deref(), Some("building"));
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "the bound is what ended it"
    );
}

/// With a terminal the group rule keeps the child in the caller's group,
/// and its bound ends the child alone: a last-line run on a terminal is
/// not left running past the report.
#[test]
fn a_last_line_run_on_a_terminal_is_ended_by_its_bound() {
    let d = support::dir("tty");
    let mut c = d.script("run", "sleep 5");
    let e = run(
        "nap",
        &mut c,
        None,
        support::SHORT,
        Kill::Group,
        Out::LastLine,
    )
    .expect_err("the sleep outlives its bound");
    assert!(e.timed_out);
    assert_eq!(e.last_line, None, "it said nothing");
}
