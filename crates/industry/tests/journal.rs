//! The host's journal line of a drain, an undrain, an upgrade and each gate
//! request: its time, its text, and what `logger` is asked.

use std::cell::RefCell;
use std::io;

use chrono::{TimeZone, Utc};
use industry::backend::Output;
use industry::create::Runner;
use industry::journal::{GATE, args, line, write};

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
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let mut call = vec![program.to_owned()];
        call.extend(args.iter().cloned());
        self.calls.borrow_mut().push(call);
        Ok(Output {
            status: self.status,
            stdout: Vec::new(),
            stderr: "logger: socket /dev/log: No such file or directory".to_owned(),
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
    write(&f, GATE, "x: y").unwrap();
    assert_eq!(
        *f.calls.borrow(),
        [vec!["logger", "-t", GATE, "--", "x: y"]]
    );
}

#[test]
fn a_logger_that_fails_is_an_error_that_says_why() {
    for status in [Some(1), None] {
        let e = write(&Fake::exiting(status), GATE, "x").unwrap_err();
        assert!(e.contains("the journal"), "{e}");
        assert!(e.contains("/dev/log"), "{e}");
    }
}

/// `industry factory <verb> acme-web` on the example settings, with a
/// `logger` that writes to a file of the test's and an `incus` that refuses
/// everything: its exit code and what it wrote to the journal.
fn factory(verb: &str) -> (i32, String) {
    use std::os::unix::fs::PermissionsExt as _;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-journal-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let journal = d.join("journal");
    let logger = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
        journal.display()
    );
    let incus = "#!/bin/sh\necho 'Error: not allowed in this test' >&2\nexit 1\n";
    for (name, text) in [("logger", logger.as_str()), ("incus", incus)] {
        let path = d.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let path = std::env::var("PATH").unwrap_or_default();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["factory", verb, "acme-web", "--repo"])
        .arg(&example)
        .env("PATH", format!("{}:{path}", d.display()))
        .output()
        .expect("the command runs");
    let written = std::fs::read_to_string(&journal).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    (out.status.code().unwrap_or(-1), written)
}

#[test]
fn a_drain_or_undrain_from_the_command_line_leaves_its_line_in_the_journal() {
    for verb in ["drain", "undrain"] {
        let (code, written) = factory(verb);
        assert_eq!(code, 1, "the test's incus refuses: {written}");
        let texts: Vec<_> = written
            .lines()
            .map(|l| {
                let rest = l
                    .strip_prefix("-t industry-factory -- ")
                    .unwrap_or_else(|| panic!("tagged: {written}"));
                let (at, text) = rest.split_once(' ').unwrap();
                chrono::DateTime::parse_from_rfc3339(at).unwrap_or_else(|e| panic!("{at}: {e}"));
                text
            })
            .collect();
        assert_eq!(texts.len(), 2, "started, then the outcome: {written}");
        // On the host before the drain waits: a Ctrl-C there still leaves it.
        assert_eq!(texts[0], format!("factory {verb} acme-web: started"));
        let text = texts[1];
        assert!(
            text.starts_with(&format!("factory {verb} acme-web: stopped: ")),
            "{text}"
        );
        assert!(text.contains("not allowed in this test"), "{text}");
    }
}

#[test]
fn a_start_from_the_command_line_leaves_no_journal_line() {
    let (_, written) = factory("start");
    assert!(written.is_empty(), "{written}");
}
