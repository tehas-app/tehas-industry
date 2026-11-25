//! A rollout holds its lock for every step and lets it go on every
//! outcome: done, a refused step, a failed check, or a lock it never got.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use fleet::rollout::{self, Holder, Locked, Step, Stopped};
use fleet::{Output, Runner};
use provision::layout::Layout;
use testing::TestDir;

/// Something another process does to the host while a step runs.
type During = Option<(&'static str, Box<dyn FnOnce()>)>;

/// Answers each program with its status, or an error for `missing`, and
/// at every step tries the lock as another rollout would.
struct Fake {
    layout: Layout,
    /// Run once, while the step of this program runs: what another
    /// process does to the host meanwhile.
    during: RefCell<During>,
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
            during: RefCell::new(None),
            fails: Vec::new(),
            missing: Vec::new(),
            ran: RefCell::new(Vec::new()),
            held: RefCell::new(Vec::new()),
        }
    }

    fn call(&self, program: &str) -> io::Result<Output> {
        self.ran.borrow_mut().push(program.to_owned());
        let now = self
            .during
            .borrow()
            .as_ref()
            .is_some_and(|(p, _)| *p == program);
        if now && let Some((_, f)) = self.during.borrow_mut().take() {
            f();
        }
        let other = rollout::take(&self.layout, &other());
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
    rollout::take(l, &other()).is_ok()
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
    let _held = rollout::take(&l, &other()).unwrap();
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

const PLAN: &[u8] = br#"{"format":1,"industry":"tehas","settings":"","release":{"from":"","to":""},"factories":[]}"#;
const SHOWN: fleet::Seconds = 1_794_000_000;

fn key() -> fleet::approval::Key {
    fleet::approval::Key::from_bytes(&[5; 32]).unwrap()
}

/// Two factories, each drained, moved and undrained. Only the drain of each
/// is a step boundary.
fn factories() -> Vec<Step> {
    vec![
        Step::check("check the host", "look", &[]),
        Step::act("drain a", "drain-a", &[]),
        Step::act("move a", "move-a", &[]).within(),
        Step::act("undrain a", "undrain-a", &[]).within(),
        Step::act("drain b", "drain-b", &[]),
        Step::act("move b", "move-b", &[]).within(),
        Step::act("undrain b", "undrain-b", &[]).within(),
    ]
}

fn names(s: &[&str]) -> Vec<String> {
    s.iter().map(|x| (*x).to_owned()).collect()
}

/// The check a rollout makes before each step: the ticket against the plan
/// file the host has now, at the time `clock` gives.
fn approval(
    l: &Layout,
    t: &fleet::approval::Ticket,
    clock: &RefCell<fleet::Seconds>,
) -> Result<(), String> {
    let plan = std::fs::read(l.plan_file()).map_err(|e| format!("the plan: {e}"))?;
    fleet::approval::verify(&key(), &plan, t, t.expires, *clock.borrow()).map_err(|e| e.to_string())
}

fn cancelled_after_a() -> Stopped {
    Stopped::Cancelled {
        why: String::new(),
        done: names(&["check the host", "drain a", "move a", "undrain a"]),
        left: names(&["drain b", "move b", "undrain b"]),
    }
}

fn without_why(e: Stopped) -> (Stopped, String) {
    match e {
        Stopped::Cancelled { why, done, left } => (
            Stopped::Cancelled {
                why: String::new(),
                done,
                left,
            },
            why,
        ),
        e => panic!("not cancelled: {e:?}"),
    }
}

#[test]
fn an_unlock_mid_step_stops_the_run_at_the_next_boundary_with_no_factory_drained() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    std::fs::write(l.plan_file(), PLAN).unwrap();
    let t = fleet::approval::sign(&key(), PLAN, SHOWN);
    let clock = RefCell::new(SHOWN + 1);
    let fake = Fake::new(&l);
    let unlocked = l.clone();
    // The unlock comes from another process while a's move runs.
    *fake.during.borrow_mut() = Some((
        "move-a",
        Box::new(move || {
            let u = fleet::unlock::void_and_clear(&unlocked, "tehas", false).unwrap();
            assert!(matches!(u.lock, fleet::unlock::Lock::Held(_)), "{u:?}");
        }),
    ));
    let e = rollout::run_while(
        &fake,
        &l,
        &me(),
        &factories(),
        &mut || approval(&l, &t, &clock),
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(e.code(), 1);
    let message = e.message();
    assert!(message.contains("nothing cut short"), "{message}");
    assert!(
        message.contains("Done: check the host; drain a; move a; undrain a"),
        "{message}"
    );
    assert!(
        message.contains("Not done: drain b; move b; undrain b"),
        "{message}"
    );
    let (e, why) = without_why(e);
    assert_eq!(e, cancelled_after_a());
    assert!(why.contains("the plan"), "{why}");
    // The step running finished, a's undrain ran, b was never drained.
    assert_eq!(
        *fake.ran.borrow(),
        ["look", "drain-a", "move-a", "undrain-a"]
    );
    assert!(free(&l));
}

#[test]
fn an_expired_ticket_stops_the_run_the_same_way() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    std::fs::write(l.plan_file(), PLAN).unwrap();
    let t = fleet::approval::sign(&key(), PLAN, SHOWN);
    let clock = std::rc::Rc::new(RefCell::new(SHOWN + 1));
    let fake = Fake::new(&l);
    let later = clock.clone();
    *fake.during.borrow_mut() = Some((
        "move-a",
        Box::new(move || *later.borrow_mut() = t_expires()),
    ));
    let e = rollout::run_while(
        &fake,
        &l,
        &me(),
        &factories(),
        &mut || approval(&l, &t, &clock),
        &mut |_| {},
    )
    .unwrap_err();
    let (e, why) = without_why(e);
    assert_eq!(e, cancelled_after_a());
    assert!(why.contains("expired"), "{why}");
    assert_eq!(
        *fake.ran.borrow(),
        ["look", "drain-a", "move-a", "undrain-a"]
    );
    assert!(free(&l));
}

fn t_expires() -> fleet::Seconds {
    SHOWN + fleet::approval::TICKET_LIFE
}

#[test]
fn an_unlock_before_the_start_runs_nothing() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    std::fs::write(l.plan_file(), PLAN).unwrap();
    let t = fleet::approval::sign(&key(), PLAN, SHOWN);
    let clock = RefCell::new(SHOWN + 1);
    fleet::unlock::void_and_clear(&l, "tehas", false).unwrap();
    let fake = Fake::new(&l);
    let e = rollout::run_while(
        &fake,
        &l,
        &me(),
        &factories(),
        &mut || approval(&l, &t, &clock),
        &mut |_| {},
    )
    .unwrap_err();
    let (e, _) = without_why(e);
    assert!(
        matches!(&e, Stopped::Cancelled { done, left, .. } if done.is_empty() && left.len() == 7),
        "{e:?}"
    );
    assert!(fake.ran.borrow().is_empty());
    assert!(free(&l));
}

#[test]
fn a_holding_approval_runs_every_step() {
    let dir = TestDir::new("fleet-rollout");
    let l = host(&dir);
    std::fs::write(l.plan_file(), PLAN).unwrap();
    let t = fleet::approval::sign(&key(), PLAN, SHOWN);
    let clock = RefCell::new(SHOWN + 1);
    let fake = Fake::new(&l);
    let mut asked = 0;
    rollout::run_while(
        &fake,
        &l,
        &me(),
        &factories(),
        &mut || {
            asked += 1;
            approval(&l, &t, &clock)
        },
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(fake.ran.borrow().len(), 7);
    assert_eq!(asked, 3, "before the check and before each drain");
}
