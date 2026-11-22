//! `industry-workshop -c`, the shell that bounds each command a
//! millwright's pi runs: run as the built program, so here beside it.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use testing::TestDir;
use workshop_sessions::leftovers::{self, MARK_ENV};
use workshop_sessions::shell::BOUND_ENV;

fn dir() -> TestDir {
    TestDir::new("workshop-shell")
}

/// A mark no other test's process carries.
fn unique_mark(what: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "test.{what}.{}.{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )
}

/// `industry-workshop -c command`, as pi starts it: in a process group of
/// its own, with `bound` in its environment when given, and `mark` on it
/// and on all it starts.
fn shell_command(command: &str, bound: Option<&str>, mark: &str) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-workshop"));
    c.arg("-c")
        .arg(command)
        .env_remove(BOUND_ENV)
        .env(MARK_ENV, mark)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(b) = bound {
        c.env(BOUND_ENV, b);
    }
    c
}

/// Waits up to ten seconds for no live process to carry `mark`.
fn until_none_marked(mark: &str) {
    let by = Instant::now() + Duration::from_secs(10);
    loop {
        let left = leftovers::marked(Path::new("/proc"), mark, std::process::id());
        if left.is_empty() {
            return;
        }
        assert!(Instant::now() < by, "still running: {left:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_command_that_returns_exits_as_it_does_with_its_output() {
    let mark = unique_mark("returns");
    let out = shell_command("echo out; echo err >&2; exit 3", Some("10"), &mark)
        .process_group(0)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "out\n");
    assert_eq!(String::from_utf8_lossy(&out.stderr), "err\n");
}

#[test]
fn a_command_that_never_returns_is_killed_with_all_it_started_at_the_bound() {
    let mark = unique_mark("hangs");
    let began = Instant::now();
    // The shape that held a pass: a command substitution waiting on a
    // process that never exits.
    let out = shell_command("PORT=$(sleep 600); echo never", Some("10"), &mark)
        .process_group(0)
        .output()
        .unwrap();
    let took = began.elapsed();
    assert!(took >= Duration::from_secs(10), "{took:?}");
    assert!(took < Duration::from_secs(60), "{took:?}");
    assert_eq!(out.status.signal(), Some(9), "{:?}", out.status);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("never"));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("ran for 10 seconds") && err.contains("MW_COMMAND_TIMEOUT"),
        "{err}"
    );
    until_none_marked(&mark);
}

#[test]
fn a_bad_bound_runs_nothing() {
    let d = dir();
    let touched = d.path().join("ran");
    let mark = unique_mark("bad-bound");
    let out = shell_command(&format!("touch {}", touched.display()), Some("1h"), &mark)
        .process_group(0)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("MW_COMMAND_TIMEOUT \"1h\""));
    assert!(!touched.exists());
}

#[test]
fn a_shell_in_its_callers_group_runs_nothing() {
    let d = dir();
    let touched = d.path().join("ran");
    let mark = unique_mark("no-group");
    // Killing its group would kill this test.
    let out = shell_command(&format!("touch {}", touched.display()), None, &mark)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("process group of its own"));
    assert!(!touched.exists());
}
