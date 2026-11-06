//! A rollout holds its lock for every step and lets it go on every
//! outcome: done, a refused step, a failed check, or a lock it never got.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use fleet::layout::Layout;
use fleet::lock::{self, Holder, Locked};
use fleet::rollout::{self, Step, Stopped};
use fleet::run::{Output, Runner};
use testing::TestDir;

/// Answers each program with its status, or an error for `missing`, and
/// at every step tries the lock as another rollout would.
struct Fake {
    layout: Layout,
    fails: Vec<(&'static str, i32)>,
    missing: Vec<&'static str>,
    ran: RefCell<Vec<String>>,
    /// For each step: whether the lock was held while it ran.
    held: RefCell<Vec<bool>>,
}

impl Fake {
    fn new(layout: &Layout) -> Fake {
        Fake {
            layout: layout.clone(),
            fails: Vec::new(),
            missing: Vec::new(),
            ran: RefCell::new(Vec::new()),
            held: RefCell::new(Vec::new()),
        }
    }

    fn call(&self, program: &str) -> io::Result<Output> {
        self.ran.borrow_mut().push(program.to_owned());
        let other = lock::take(&self.layout, &other());
        self.held
            .borrow_mut()
            .push(matches!(other, Err(Locked::Held { .. })));
        if self.missing.contains(&program) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not found"));
        }
        let status = self
            .fails
            .iter()
            .find(|(p, _)| *p == program)
            .map_or(0, |(_, s)| *s);
        Ok(Output {
            status: Some(status),
            stdout: Vec::new(),
            stderr: String::new(),
        })
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, _: &[String]) -> io::Result<Output> {
        self.call(program)
    }
    fn run(&self, program: &str, _: &[String]) -> io::Result<Output> {
        self.call(program)
    }
    fn input(&self, program: &str, _: &[String], _: &[u8]) -> io::Result<Output> {
        self.call(program)
    }
}

fn host(dir: &Path) -> Layout {
    let l = Layout::under(dir);
    std::fs::create_dir_all(l.fleet()).unwrap();
    l
}

fn me() -> Holder {
    Holder {
        industry: "tehas".to_owned(),
        pid: 100,
        since: 1,
    }
}

fn other() -> Holder {
    Holder {
        industry: "tehas".to_owned(),
        pid: 200,
        since: 2,
    }
}

fn steps() -> Vec<Step> {
    vec![
        Step::act("move the release", "move", &["v1"]),
        Step::check("check the release", "look", &["v1"]),
        Step::act("move a factory", "factory", &["tehas"]),
    ]
}

fn free(l: &Layout) -> bool {
    lock::take(l, &other()).is_ok()
}

#[test]
fn every_step_runs_under_the_lock_and_it_is_free_after() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    let fake = Fake::new(&l);
    let mut said = Vec::new();
    rollout::run(&fake, &l, &me(), &steps(), &mut |s| said.push(s.to_owned())).unwrap();
    assert_eq!(*fake.ran.borrow(), ["move", "look", "factory"]);
    assert_eq!(*fake.held.borrow(), [true, true, true]);
    assert_eq!(
        said,
        ["move the release", "check the release", "move a factory"]
    );
    assert!(free(&l));
}

#[test]
fn a_refused_step_stops_the_run_and_lets_the_lock_go() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    let mut fake = Fake::new(&l);
    fake.fails.push(("move", 3));
    let e = rollout::run(&fake, &l, &me(), &steps(), &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        Stopped::Refused {
            step: "move the release".to_owned(),
            why: "exit 3".to_owned()
        }
    );
    assert_eq!(e.code(), 1);
    assert_eq!(*fake.ran.borrow(), ["move"]);
    assert!(free(&l));
}

#[test]
fn a_step_that_cannot_start_is_refused_and_lets_the_lock_go() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    let mut fake = Fake::new(&l);
    fake.missing.push("factory");
    let e = rollout::run(&fake, &l, &me(), &steps(), &mut |_| {}).unwrap_err();
    assert!(
        matches!(&e, Stopped::Refused { step, .. } if step == "move a factory"),
        "{e:?}"
    );
    assert!(free(&l));
}

#[test]
fn a_failed_check_stops_the_run_and_lets_the_lock_go() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    let mut fake = Fake::new(&l);
    fake.fails.push(("look", 1));
    let e = rollout::run(&fake, &l, &me(), &steps(), &mut |_| {}).unwrap_err();
    assert_eq!(
        e,
        Stopped::Check {
            step: "check the release".to_owned(),
            why: "exit 1".to_owned()
        }
    );
    assert!(e.message().contains("the check failed"), "{}", e.message());
    assert_eq!(*fake.ran.borrow(), ["move", "look"]);
    assert!(free(&l));
}

#[test]
fn a_held_lock_runs_nothing_and_exits_75() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    let _held = lock::take(&l, &other()).unwrap();
    let fake = Fake::new(&l);
    let e = rollout::run(&fake, &l, &me(), &steps(), &mut |_| {}).unwrap_err();
    assert!(matches!(e, Stopped::Lock(Locked::Held { .. })), "{e:?}");
    assert_eq!(e.code(), 75);
    assert!(
        e.message().contains("process 200 since 2"),
        "{}",
        e.message()
    );
    assert!(fake.ran.borrow().is_empty());
}
