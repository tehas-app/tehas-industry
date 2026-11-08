//! `industry-workshop -c`, the shell that bounds each command a
//! millwright's pi runs, and the leftovers a stopped pi is cleared of.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use workshop::leftovers::{self, MARK_ENV};
use workshop::shell::{self, BOUND_ENV, PiShell};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "workshop-shell-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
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
fn the_bound_defaults_to_ten_minutes_and_refuses_a_bad_value() {
    assert_eq!(shell::bound(None), Ok(Duration::from_secs(600)));
    assert_eq!(shell::bound(Some("45")), Ok(Duration::from_secs(45)));
    for bad in ["", "5", "3601", "10m", "060", "-1"] {
        let e = shell::bound(Some(bad)).unwrap_err();
        assert!(e.starts_with("MW_COMMAND_TIMEOUT"), "{bad}: {e}");
    }
}

#[test]
fn leading_a_group_is_read_after_the_command_name() {
    assert!(shell::leads_group("42 (bash) S 1 42 42 0 -1", 42));
    assert!(!shell::leads_group("42 (bash) S 1 7 7 0 -1", 42));
    // A name with a space and a parenthesis cannot shift the fields.
    assert!(shell::leads_group("42 (a) b 1 9) S 1 42 42 0", 42));
    assert!(!shell::leads_group("", 42));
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
    let touched = d.0.join("ran");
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
    let touched = d.0.join("ran");
    let mark = unique_mark("no-group");
    // Killing its group would kill this test.
    let out = shell_command(&format!("touch {}", touched.display()), None, &mark)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("process group of its own"));
    assert!(!touched.exists());
}

#[test]
fn pi_settings_name_the_shell_and_keep_the_rest() {
    let d = dir();
    let settings = d.0.join("agent/settings.json");
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    shell.install().unwrap();
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap()
    };
    assert_eq!(read()["shellPath"], "/usr/local/bin/industry-workshop");
    std::fs::write(&settings, r#"{"theme":"dark","shellPath":"/bin/zsh"}"#).unwrap();
    shell.install().unwrap();
    assert_eq!(read()["shellPath"], "/usr/local/bin/industry-workshop");
    assert_eq!(read()["theme"], "dark");
}

#[test]
fn pi_settings_that_are_not_an_object_are_refused_and_left() {
    let d = dir();
    let settings = d.0.join("settings.json");
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    for bad in ["{not json", "[]"] {
        std::fs::write(&settings, bad).unwrap();
        let e = shell.install().unwrap_err();
        assert!(e.contains("not a JSON object"), "{e}");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), bad);
    }
}

#[test]
fn leftovers_with_the_mark_are_killed_and_others_left() {
    let mark = unique_mark("left");
    let other = unique_mark("other");
    let mut left = Command::new("sleep")
        .arg("600")
        .env(MARK_ENV, &mark)
        .spawn()
        .unwrap();
    let mut kept = Command::new("sleep")
        .arg("600")
        .env(MARK_ENV, &other)
        .spawn()
        .unwrap();
    let found = leftovers::marked(Path::new("/proc"), &mark, std::process::id());
    assert_eq!(found, vec![left.id()]);
    assert_eq!(leftovers::kill(&mark), 1);
    assert_eq!(left.wait().unwrap().signal(), Some(9));
    assert_eq!(kept.try_wait().unwrap(), None);
    let _ = kept.kill();
    let _ = kept.wait();
}
