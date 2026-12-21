//! What [`bounded::program`] starts has the real group of the process that
//! started it, also where that process holds another group.

use std::process::{Command, Stdio};

/// Where the copy of this test writes what it read; unset in the test.
const REPORT: &str = "BOUNDED_TEST_GROUPS";

/// The real, effective and saved group of a `/proc/<pid>/status`.
fn groups(status: &str) -> Vec<u32> {
    let line = status
        .lines()
        .find_map(|l| l.strip_prefix("Gid:"))
        .expect("a line of the groups");
    line.split_whitespace()
        .take(3)
        .map(|n| n.parse().unwrap())
        .collect()
}

/// The groups of a program that `command` starts.
fn started(mut command: Command) -> String {
    let out = command
        .arg("/proc/self/status")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    format!("{:?}", groups(&String::from_utf8(out.stdout).unwrap()))
}

/// A copy of this very test, installed so that it runs with another group of
/// the user's as its effective one, starts `cat` by [`bounded::program`], which
/// gives it the real group, and by a plain command, to show that the copy does
/// hold the other one. A user with one group alone, or a temp folder that takes
/// no such file, leaves both groups equal, and then the two ways are the same.
#[test]
fn a_program_starts_with_the_real_group() {
    if let Some(at) = std::env::var_os(REPORT) {
        let own = std::fs::read_to_string("/proc/self/status").unwrap();
        let report = [
            format!("{:?}", groups(&own)),
            started(bounded::program("cat")),
            started(Command::new("cat")),
        ];
        std::fs::write(at, report.join("\n")).unwrap();
        return;
    }
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let real = groups(&status)[0];
    let other = status
        .lines()
        .find_map(|l| l.strip_prefix("Groups:"))
        .into_iter()
        .flat_map(str::split_whitespace)
        .map(|n| n.parse::<u32>().unwrap())
        .find(|g| *g != real)
        .unwrap_or(real);
    let dir = testing::TestDir::new("bounded-program");
    let copy = dir.path().join("copy");
    let made = Command::new("install")
        .args(["-m", "2755", "-g", &other.to_string(), "--"])
        .arg(std::env::current_exe().unwrap())
        .arg(&copy)
        .status()
        .unwrap();
    assert!(made.success(), "the copy is installed");
    let report = dir.path().join("report");
    let ran = Command::new(&copy)
        .args(["--exact", "program::a_program_starts_with_the_real_group"])
        .env(REPORT, &report)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(ran.success(), "the copy ran");
    let report = std::fs::read_to_string(&report).unwrap();
    let [own, program, plain] = report.lines().collect::<Vec<_>>()[..] else {
        panic!("three lines: {report}");
    };
    println!("the copy {own}, its program {program}, a plain start {plain}");
    assert_eq!(program, format!("{:?}", [real; 3]), "the copy ran as {own}");
    let held = own.split(", ").nth(1).expect("an effective group");
    assert_eq!(
        plain,
        format!("[{real}, {held}, {held}]"),
        "a plain start hands the group on"
    );
}
