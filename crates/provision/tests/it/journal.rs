//! The host's journal line of a drain, an undrain, an upgrade and each gate
//! request: its time, its text, and what `logger` is asked.

use std::cell::RefCell;
use std::io;

use chrono::{TimeZone, Utc};
use provision::Output;
use provision::create::Runner;
use provision::{GATE, args, journal_write, line};

struct Fake {
    status: Option<i32>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl Fake {
    fn exiting(status: Option<i32>) -> Fake {
        Fake {
            status,
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl Runner for Fake {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let mut call = vec![program.to_owned()];
        call.extend(args.iter().cloned());
        self.calls.borrow_mut().push(call);
        Ok(Output {
            status: self.status,
            stdout: Vec::new(),
            stderr: "logger: socket /dev/log: No such file or directory".to_owned(),
            stderr_bytes: 0,
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

#[test]
fn the_line_starts_with_the_utc_time() {
    let at = Utc.with_ymd_and_hms(2026, 11, 1, 9, 30, 5).unwrap();
    assert_eq!(
        line(at, "factory drain tehas: drained"),
        "2026-11-01T09:30:05Z factory drain tehas: drained"
    );
}

/// A machine's words are in the text: they make no line of their own, carry
/// no control character, and are cut where one argument could be too long.
#[test]
fn the_line_is_one_plain_line_of_a_bounded_length() {
    let at = Utc.with_ymd_and_hms(2026, 11, 1, 9, 30, 5).unwrap();
    let said = line(
        at,
        "factory upgrade a: stopped: x\nfactory drain b: \u{1b}[2Jdone",
    );
    assert_eq!(
        said,
        "2026-11-01T09:30:05Z factory upgrade a: stopped: x factory drain b:  [2Jdone"
    );
    let long = line(at, &format!("a{}", "\u{e9}".repeat(200_000)));
    assert!(long.len() < 5000, "{}", long.len());
    assert!(long.ends_with("\u{e9} ... (cut)"), "{long}");
}

#[test]
fn the_line_is_one_argument_after_the_options() {
    assert_eq!(
        args(GATE, "-n factory drain tehas"),
        [
            "-t",
            "industry-millwright-gate",
            "--",
            "-n factory drain tehas"
        ]
    );
}

#[test]
fn write_asks_logger_once() {
    let f = Fake::exiting(Some(0));
    journal_write(&f, GATE, "x: y").unwrap();
    assert_eq!(
        *f.calls.borrow(),
        [vec!["logger", "-t", GATE, "--", "x: y"]]
    );
}

#[test]
fn a_logger_that_fails_is_an_error_that_says_why() {
    for status in [Some(1), None] {
        let e = journal_write(&Fake::exiting(status), GATE, "x").unwrap_err();
        assert!(e.contains("the journal"), "{e}");
        assert!(e.contains("/dev/log"), "{e}");
    }
}
