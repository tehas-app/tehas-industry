//! A program that is killed while it has the lock and writes.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use messages::Write;
use messages_store::{Errand, Store};

use crate::support::{File, START, lock, placed, project, request, us, writing};

/// Set for the program that is killed: the path of its file.
const FILE: &str = "MESSAGES_STORE_TEST_FILE";

/// The line it writes once the write is begun.
const BEGUN: &str = "it is begun";

/// No test of its own: the others run it as a program of its own and kill it.
/// It stops by itself should nobody do so.
#[test]
fn begins_and_waits_until_it_is_killed() {
    let Some(path) = std::env::var_os(FILE) else {
        return;
    };
    let mut s = Store::open(path.as_ref()).unwrap();
    let held = lock(&s);
    let w = s.writes().unwrap().read.remove(0);
    s.begin(&held, &w, START, &us(), &project("acme/port"))
        .unwrap();
    println!("\n{BEGUN}");
    std::thread::sleep(Duration::from_secs(20));
}

fn begun_by_another(file: &File) -> Child {
    let mut other = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--nocapture",
            "killed::begins_and_waits_until_it_is_killed",
        ])
        .env(FILE, file.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(other.stdout.take().unwrap()).lines();
    assert!(lines.any(|l| l.unwrap() == BEGUN));
    other
}

#[test]
fn killed_after_begun_stays_begun() {
    let file = File::new();
    let id = placed(&mut file.open(), &request(1), 1);
    let mut other = begun_by_another(&file);
    other.kill().unwrap();
    other.wait().unwrap();
    let w = writing(&file.open(), id, &Errand::Issue);
    let Write::Begun {
        first, tries: 1, ..
    } = w.write
    else {
        panic!("{w:?}");
    };
    assert_eq!((first, w.account), (START, Some(us())));
}

#[test]
fn a_lock_is_one_processs() {
    let file = File::new();
    let s = file.open();
    placed(&mut file.open(), &request(1), 1);
    let mut other = begun_by_another(&file);
    assert!(s.lock().unwrap().is_none());
    // The system lets go of it, whatever the other one was at.
    other.kill().unwrap();
    other.wait().unwrap();
    let held = lock(&s);
    // A second pass of this very process has to wait as well, wherever the
    // lock went with a call.
    assert!(file.open().lock().unwrap().is_none());
    let with_the_call = std::thread::spawn(move || drop(held));
    with_the_call.join().unwrap();
    lock(&s);
}

/// A lock file that was taken away while it was locked is another one.
#[test]
fn a_lock_file_that_was_taken_away_is_made_again() {
    let file = File::new();
    let s = file.open();
    drop(lock(&s));
    std::fs::remove_file(file.path().with_extension("lock")).unwrap();
    let _held = lock(&s);
    assert!(s.lock().unwrap().is_none());
}
