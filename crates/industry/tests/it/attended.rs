//! A command that waits for a unit of systemd's, interrupted by a real
//! signal: the unit is a process of the test's own here, and `systemctl stop`
//! a command that ends it (tehas-app/tehas-industry#3322).

use industry::host::{Attended, attend, told};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

fn sh(script: &str, at: &Path) -> Command {
    // `await FILE`, for ten seconds: no process of a test outlives it for long.
    let wait =
        "await() { n=0; until [ -e $1 ] || [ $n -ge 200 ]; do n=$((n+1)); sleep 0.05; done; }";
    let mut command = Command::new("sh");
    command
        .args(["-c", &format!("{wait}; {script}")])
        .current_dir(at);
    command
}

/// A signal is the whole process's: one test at a time sends one.
static ONE: Mutex<()> = Mutex::new(());

fn run(client: &str, stop: &str, at: &Path) -> (Attended, Vec<String>) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let said = Mutex::new(Vec::new());
    let say = |line: &str| said.lock().unwrap().push(line.to_owned());
    let ended = attend(sh(client, at), &|| sh(stop, at), &say).unwrap();
    (ended, said.into_inner().unwrap())
}

/// The signal reaches this process alone, as Ctrl-C does with the client in
/// a group of its own; the client ends when its work has.
#[test]
fn an_interrupt_ends_the_work_and_waits_for_its_end() {
    for signal in ["INT", "TERM"] {
        let dir = testing::TestDir::new("attended");
        let client = format!("kill -{signal} $PPID; await stop; sleep 0.3; touch ended; exit 143");
        let (ended, said) = run(&client, "touch stop", dir.path());
        assert_eq!(ended, Attended::Cut(Some(143)), "{signal}");
        assert!(
            dir.path().join("ended").exists(),
            "{signal}: not waited for"
        );
        assert!(said[0].starts_with("interrupted: "), "{said:?}");
    }
}

/// A unit that cannot be ended goes on, and that is what is said.
#[test]
fn work_that_cannot_be_ended_goes_on() {
    let dir = testing::TestDir::new("attended");
    let client = "kill -INT $PPID; await end; touch ended";
    let (ended, _) = run(client, "echo asked >> asked; exit 1", dir.path());
    assert_eq!(ended, Attended::GoesOn);
    assert!(!dir.path().join("ended").exists());
    let asked = std::fs::read_to_string(dir.path().join("asked")).unwrap();
    assert!(asked.lines().count() > 1, "asked once only");
    std::fs::write(dir.path().join("end"), "").unwrap();
    until(|| dir.path().join("ended").exists());
}

/// The same where the program that ends it cannot be started.
#[test]
fn work_no_program_can_end_goes_on() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = testing::TestDir::new("attended");
    let client = sh("kill -INT $PPID; await end; touch ended", dir.path());
    let none = || Command::new(dir.path().join("no-such-program"));
    let ended = attend(client, &none, &|_| {});
    assert_eq!(ended.unwrap(), Attended::GoesOn);
    assert!(!dir.path().join("ended").exists());
    std::fs::write(dir.path().join("end"), "").unwrap();
    until(|| dir.path().join("ended").exists());
}

/// A second interrupt ends the wait alone: the end is asked for once, and the
/// work goes on ending.
#[test]
fn a_second_interrupt_ends_only_the_wait() {
    let dir = testing::TestDir::new("attended");
    let client = "kill -INT $PPID; await end; touch ended";
    let stop = "echo asked >> asked; kill -INT $PPID; await ended; touch stopped";
    let (ended, _) = run(client, stop, dir.path());
    assert_eq!(ended, Attended::Ending);
    assert!(!dir.path().join("ended").exists());
    std::fs::write(dir.path().join("end"), "").unwrap();
    until(|| dir.path().join("stopped").exists());
    let asked = std::fs::read_to_string(dir.path().join("asked")).unwrap();
    assert_eq!(
        asked,
        "asked
"
    );
}

fn until(there: impl Fn() -> bool) {
    for _ in 0..200 {
        if there() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("not in ten seconds");
}

/// A lost terminal ends the command and not its work: this test runs itself
/// as the command, which gets SIGHUP. Under `nohup` it waits on.
#[test]
fn a_lost_terminal_does_not_end_the_work() {
    const AT: &str = "ATTENDED_HANGUP_AT";
    let client = "touch begun; await go; touch done";
    if let Some(at) = std::env::var_os(AT) {
        let (ended, _) = run(client, "touch stopped", Path::new(&at));
        std::fs::write(Path::new(&at).join("ended"), format!("{ended:?}")).unwrap();
        return;
    }
    for (under, ends) in [("", "GoesOn"), ("trap '' HUP; ", "Ended(Some(0))")] {
        let dir = testing::TestDir::new("attended");
        let at = |name: &str| dir.path().join(name);
        let mut command = sh(&format!("{under}exec \"$0\" \"$@\""), dir.path());
        let mut command = command
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "attended::a_lost_terminal_does_not_end_the_work"])
            .env(AT, dir.path())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        until(|| at("begun").exists());
        let hup = sh(&format!("kill -HUP {}", command.id()), dir.path()).status();
        assert!(hup.unwrap().success());
        if under.is_empty() {
            assert!(command.wait().unwrap().success(), "it says how it came out");
        }
        std::fs::write(at("go"), "").unwrap();
        until(|| at("done").exists());
        command.wait().unwrap();
        assert_eq!(std::fs::read_to_string(at("ended")).unwrap(), ends);
        assert!(!at("stopped").exists(), "its work was asked to end");
    }
}

/// A command that ends by itself keeps its code, also when the interrupt
/// comes too late to end it.
#[test]
fn a_command_that_ends_by_itself_keeps_its_code() {
    let dir = testing::TestDir::new("attended");
    let (ended, said) = run("exit 75", "touch stop", dir.path());
    assert_eq!((ended, said.len()), (Attended::Ended(Some(75)), 0));
    assert!(!dir.path().join("stop").exists());
    let (ended, _) = run("kill -INT $PPID; exit 3", "exit 5", dir.path());
    assert_eq!(ended, Attended::Ended(Some(3)));
}

/// The program calls it from its own runtime, as `main` runs on one.
#[tokio::test]
async fn it_waits_from_within_a_runtime() {
    let dir = testing::TestDir::new("attended");
    let (ended, _) = run("exit 75", "exit 1", dir.path());
    assert_eq!(ended, Attended::Ended(Some(75)));
}

/// Each end is told as what it is: only work that ended in order is stopped,
/// and work that ran out of its time, still ends or goes on is not.
#[test]
fn each_end_is_told_as_what_it_is() {
    let rest = ["upgrade", "acme"].map(str::to_owned);
    let unit = "industry-factory-upgrade-acme-7.service";
    let of = |how| told(Ok(how), unit, &rest);
    for code in [0, 1, 75, 78] {
        assert_eq!(of(Attended::Ended(Some(code))), (code as u8, None));
    }
    for (how, part, names) in [
        (Attended::Cut(Some(143)), "was stopped by a signal", false),
        // Ended before its shell heard the signal, which systemd calls clean.
        (Attended::Cut(Some(0)), "was stopped by a signal", false),
        (Attended::Ended(Some(143)), "was stopped by a signal", false),
        (Attended::Cut(Some(1)), "did not end in order", false),
        (Attended::Ending, "is still ending in", true),
        (Attended::GoesOn, "goes on in", true),
        (Attended::Ended(None), "goes on in", true),
        (Attended::Cut(None), "goes on in", true),
    ] {
        let how_ends = how == Attended::Ending;
        let (code, line) = of(how);
        let line = line.unwrap();
        assert_eq!(code, 1, "{line}");
        assert!(line.contains(part), "{part}: {line}");
        assert_eq!(line.contains(unit), names, "{line}");
        if how_ends {
            let shows = format!("sudo journalctl -u {unit} says whether it has ended, and how");
            assert!(line.ends_with(&shows), "{line}");
        }
        assert_eq!(line.contains("stopped"), part.contains("stopped"), "{line}");
    }
}
