//! [`bounded::run`] with [`bounded::Out::Capture`]: the size is held as the
//! answer comes, on both ends of the output.

use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use bounded::{Kill, Out, run, too_long};

use super::support;

const CAP: usize = 4096;

/// A program that says more than is read, on either end, and then holds its
/// pipe open: the run ends it at the size, not at the bound, reaps it, gives
/// on nothing of the answer, and says which command it was.
#[test]
fn an_answer_that_is_too_long_ends_its_command_and_is_not_used() {
    for end in [1, 2] {
        let d = support::dir("toolong");
        let mut c = d.script(
            "run",
            &format!(
                "echo $$ > {}/pid; head -c {} /dev/zero >&{end}; exec sleep 30",
                d.path.display(),
                CAP * 4
            ),
        );
        let began = Instant::now();
        let e = run(
            "talker",
            &mut c,
            None,
            Duration::from_secs(20),
            Kill::Group,
            Out::Capture(CAP),
        )
        .expect_err("an answer past the size is no answer");
        assert_eq!(e.why, too_long("talker", CAP));
        assert!(
            e.why
                .starts_with("talker: its answer was longer than the 4096 bytes")
        );
        assert_eq!((e.kind, e.timed_out), (ErrorKind::FileTooLarge, false));
        assert!(e.stdout.is_empty() && e.stderr.is_empty(), "half an answer");
        assert!(
            began.elapsed() < Duration::from_secs(10),
            "ended at the bound"
        );
        let pid = std::fs::read_to_string(d.path.join("pid")).expect("the pid");
        assert!(pid.trim().parse::<u32>().is_ok(), "{pid}");
        assert!(
            !Path::new("/proc").join(pid.trim()).exists(),
            "the command was left running or not reaped"
        );
    }
}

/// A command that is done before the size is looked at gets the same answer,
/// and one that says just as much as is read is read whole.
#[test]
fn the_size_holds_for_a_command_that_ends_by_itself() {
    let said = |n: usize| {
        let d = support::dir("exact");
        let mut c = d.script("run", &format!("head -c {n} /dev/zero"));
        let bound = Duration::from_secs(10);
        run("sayer", &mut c, None, bound, Kill::Child, Out::Capture(CAP))
    };
    assert_eq!(said(CAP).expect("it fits").stdout.len(), CAP);
    let e = said(CAP + 1).expect_err("one byte too many");
    assert_eq!(e.why, too_long("sayer", CAP));
}
