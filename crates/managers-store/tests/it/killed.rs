//! A program that is killed while it writes.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use managers::{About, Grounds, MatterState};

use crate::support::{File, press, proposed};
use managers_store::Store;

/// Set for the program that is killed: the path of its file.
const FILE: &str = "MANAGERS_STORE_TEST_FILE";

/// The line it writes after each answer.
const WROTE: &str = "one more answer";

/// No test of its own: `a_kill_leaves_all_or_nothing` runs it as a program of
/// its own and kills it. It stops by itself should nobody do so.
#[test]
fn writes_until_it_is_killed() {
    let Some(path) = std::env::var_os(FILE) else {
        return;
    };
    let mut s = Store::open(path.as_ref()).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    // A ticket of its own for each: the same thing is not asked twice.
    let first = s.questions().unwrap().len() as u64 + 1;
    for n in (first..).take_while(|_| Instant::now() < until) {
        let (_, q) = proposed(&mut s, n);
        press(&mut s, q, n, 1).unwrap();
        println!("\n{WROTE}");
    }
}

#[test]
fn a_kill_leaves_all_or_nothing() {
    let file = File::new();
    drop(file.open());
    let mut had = 0;
    for round in 0..8 {
        let mut writer = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--nocapture",
                "killed::writes_until_it_is_killed",
            ])
            .env(FILE, file.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // Kept until after the kill: a closed pipe would stop it first.
        let mut lines = BufReader::new(writer.stdout.take().unwrap()).lines();
        let wrote = lines.by_ref().map(Result::unwrap).filter(|l| l == WROTE);
        assert_eq!(wrote.take(2).count(), 2);
        // Another place in its work each time.
        std::thread::sleep(Duration::from_micros(round * 370));
        writer.kill().unwrap();
        assert_eq!(writer.wait().unwrap().code(), None, "it ended by itself");
        drop(lines);

        let s = file.open();
        let records = s.records().unwrap();
        assert!(records.len() >= had + 2);
        had = records.len();
        let questions = s.questions().unwrap();
        for q in &questions {
            let About::Matter(m) = q.about else {
                panic!("{q:?}");
            };
            let m = s.matter(m).unwrap().unwrap();
            assert_eq!(m.question, Some(q.no));
            let own = records.iter().filter(
                |r| matches!(r.grounds, Grounds::Press { question, .. } if question == Some(q.no)),
            );
            let own: Vec<_> = own.map(|r| r.no).collect();
            match m.state {
                MatterState::Proposed => assert!(own.is_empty() && q.ended.is_none()),
                MatterState::Decided(no) => assert!(own == [no] && q.ended.is_some()),
                other => panic!("{other:?}"),
            }
        }
        let open = questions.iter().filter(|q| q.ended.is_none()).count();
        assert_eq!(questions.len(), had + open);
    }
}
