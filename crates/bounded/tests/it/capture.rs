//! [`bounded::run`] with [`bounded::Out::Capture`]: what a run keeps, and
//! what it says when the bound ends it.

use std::time::{Duration, Instant};

use bounded::{Kill, Out, no_answer, run, run_until_silent};

use super::support;

#[test]
fn a_run_that_exits_gives_its_status_and_what_it_printed() {
    let d = support::dir("exits");
    let mut c = d.script("run", "printf out; echo err >&2; exit 3");
    let ran = run(
        "one",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect("it exits");
    assert_eq!(ran.status.code(), Some(3));
    assert_eq!(ran.stdout, b"out");
    assert_eq!(ran.stderr, b"err\n");
    assert_eq!(ran.last_line, None, "only a last-line run keeps one");
}

#[test]
fn the_input_reaches_the_child() {
    let d = support::dir("input");
    let mut c = d.script("run", "cat");
    let ran = run(
        "cat",
        &mut c,
        Some(b"hello"),
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect("it exits");
    assert_eq!(ran.stdout, b"hello");
    assert!(ran.status.success(), "{ran:?}");
}

/// The rule of a large input: a child that ends before taking any of it
/// breaks the pipe, and its own exit is the answer.
#[test]
fn a_child_that_ends_without_taking_its_input_still_gives_its_status() {
    let d = support::dir("unwiped");
    let mut c = d.script("run", "exit 3");
    let payload = vec![b'x'; 2 * 1024 * 1024 + 7];
    let ran = run(
        "post",
        &mut c,
        Some(&payload),
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect("the child's own answer was lost");
    assert_eq!(ran.status.code(), Some(3));
}

/// The same broken write, but the child claims success: then the write
/// failure is the failure to report.
#[test]
fn a_broken_write_counts_when_the_child_says_it_succeeded() {
    let d = support::dir("broken");
    let mut c = d.script("run", "exit 0");
    let payload = vec![b'x'; 2 * 1024 * 1024 + 7];
    let e = run(
        "post",
        &mut c,
        Some(&payload),
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("the write never landed");
    assert!(!e.timed_out, "a broken pipe is not the bound");
    assert!(e.why.starts_with("post: "), "{}", e.why);
}

#[test]
fn a_run_past_its_bound_has_no_answer_in_its_words() {
    let d = support::dir("past");
    let mut c = d.script("run", "sleep 5");
    let began = Instant::now();
    let e = run(
        "nap",
        &mut c,
        None,
        support::SHORT,
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("the sleep outlives its bound");
    assert!(e.timed_out);
    assert_eq!(e.kind, std::io::ErrorKind::TimedOut);
    assert_eq!(e.why, no_answer("nap", support::SHORT));
    assert_eq!(e.why, "nap: no answer in 200ms");
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "the bound is what ended it"
    );
}

/// The bytes it printed before the bound are kept: a report that lost them
/// is worse than no report.
#[test]
fn a_run_past_its_bound_keeps_what_it_printed() {
    let d = support::dir("early");
    let mut c = d.script("run", "echo early; sleep 30");
    // A second of bound, not the short one: the echo has to reach the pipe
    // before the bound ends the child, and a loaded machine takes longer to
    // start a shell. The bound is still what ends the run.
    let e = run(
        "talker",
        &mut c,
        None,
        Duration::from_secs(1),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("the sleep outlives its bound");
    assert_eq!(e.stdout, b"early\n");
    assert!(e.timed_out);
}

/// A child that ends but leaves its own descendant holding the pipe open
/// has no answer either: the run that reads whole must not return half of
/// a line, and the group is not killed for it, the child being reaped.
#[test]
fn a_descendant_holding_the_pipe_past_the_bound_has_no_answer() {
    let d = support::dir("holder");
    let mut c = d.script("run", "sleep 30 & exit 0");
    // A second of bound: the child must have started its background sleep
    // before it exits, and a loaded machine takes longer to start a shell;
    // the sleep holds the pipe long past the bound either way.
    let began = Instant::now();
    let e = run(
        "holder",
        &mut c,
        None,
        Duration::from_secs(1),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("the sleep behind it holds the pipe open");
    assert!(e.timed_out);
    assert_eq!(e.why, no_answer("holder", Duration::from_secs(1)));
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "the bound is what ended it"
    );
}

#[test]
fn a_program_that_is_not_there_fails_named() {
    let mut c = std::process::Command::new("/definitely/not/here");
    let e = run(
        "absent",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("it cannot start");
    assert!(!e.timed_out);
    assert_eq!(e.kind, std::io::ErrorKind::NotFound);
    assert!(e.why.starts_with("absent: "), "{}", e.why);
}

/// What the streamed run keeps: nothing, its output having gone on to ours.
#[test]
fn a_streamed_run_keeps_nothing_but_the_status() {
    let d = support::dir("stream");
    let mut c = d.script("run", "echo to-our-stdout; exit 5");
    let ran = run(
        "go",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        Out::Stream,
    )
    .expect("it exits");
    assert_eq!(ran.status.code(), Some(5));
    assert!(ran.stdout.is_empty() && ran.stderr.is_empty());
    assert_eq!(ran.last_line, None);
}

/// [`run_until_silent`] of `body`, with a second of silence.
fn until_silent(body: &str) -> Result<bounded::Ran, bounded::Fail> {
    let d = support::dir("silent");
    let mut c = d.script("run", body);
    let silence = Duration::from_secs(1);
    run_until_silent("talker", &mut c, silence, Kill::Child, 1 << 10)
}

#[test]
fn a_program_that_still_prints_is_not_ended_at_the_limit() {
    for body in [
        "for i in 1 2 3 4 5 6; do echo line $i; sleep 0.4; done; exit 3",
        "for i in 1 2 3 4 5; do echo err $i >&2; sleep 0.4; done; echo line 6; exit 3",
    ] {
        let ran = until_silent(body).unwrap();
        assert_eq!(ran.status.code(), Some(3));
        assert!(ran.stdout.ends_with(b"line 6\n"));
    }
}

/// What came before the silence is kept, half a line too, and the program is
/// not waited for to its own end.
#[test]
fn a_program_that_goes_silent_is_ended_and_what_it_said_stays() {
    let began = std::time::Instant::now();
    let fail = until_silent("echo one; printf half; echo err >&2; exec sleep 15").unwrap_err();
    assert!(fail.timed_out);
    assert_eq!(fail.why, "talker: no answer in 1s");
    assert_eq!(fail.stdout, b"one\nhalf");
    assert_eq!(fail.stderr, b"err\n");
    assert!(began.elapsed() < Duration::from_secs(10));
}
