//! A person's sandbox, placed as a cycle is placed (#1848), and its one
//! rule for life (#1849), against the fake factory of the interface posted
//! on tehas-factory #3424 (`factory_api::fake`). No real factory.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use decision::{DiskHold, Seconds};
use factory_api::factory::{Backend, Output};
use factory_api::fake::{FakeFactory, Work};
use industry_loop::control::{Life, Rescue, Rescues, Use, life};
use industry_loop::{Outcome, Person, Placement, Room, place, sweep};

const ALICE: &[u8] = b"token-of-alice-1";
const BOB: &[u8] = b"token-of-bob-1";
const HOUR: Seconds = 3_600;
const IDLE: Duration = Duration::from_secs(8 * 3_600);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 4, 9, 0, 0).unwrap()
}

fn alice() -> Person<'static> {
    Person {
        login: "alice",
        author: "Alice Example <alice@example.com>",
        token: ALICE,
    }
}

fn bob() -> Person<'static> {
    Person {
        login: "bob",
        author: "Bob Example <bob@example.com>",
        token: BOB,
    }
}

/// The factories of one pool, each a fake of its own, reached by name.
struct Line(BTreeMap<String, FakeFactory>);

impl Line {
    fn of(names: &[&str], room: usize) -> Line {
        Line(
            names
                .iter()
                .map(|n| {
                    let f = FakeFactory::new(room, t0());
                    f.person("alice", ALICE);
                    f.person("bob", BOB);
                    ((*n).to_owned(), f)
                })
                .collect(),
        )
    }

    fn get(&self, name: &str) -> &FakeFactory {
        &self.0[name]
    }

    fn members(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
}

impl Backend for Line {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        match self.0.get(factory) {
            Some(f) => f.run(factory, args).await,
            None => Err(io::Error::other("no such machine")),
        }
    }

    async fn run_input(&self, factory: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
        match self.0.get(factory) {
            Some(f) => f.run_input(factory, args, input).await,
            None => Err(io::Error::other("no such machine")),
        }
    }
}

fn pool(ceiling: u32) -> decision::Pool {
    decision::Pool {
        ceiling,
        max_wait: 86_400,
        stuck_after: 1_800,
    }
}

fn room(line: &Line, ceiling: u32) -> (decision::Pool, Vec<String>) {
    (pool(ceiling), line.members())
}

async fn place_on(
    line: &Line,
    ceiling: u32,
    factory: &str,
    person: &Person<'_>,
    rescues: &mut Rescues,
) -> Placement {
    let (p, members) = room(line, ceiling);
    let r = Room {
        pool: p,
        members: &members,
        disk_held: None,
    };
    place(line, &r, factory, person, rescues).await
}

fn wait_line(p: Placement) -> String {
    match p {
        Placement::Wait(line) => line,
        other => panic!("expected a wait, got {other:?}"),
    }
}

fn no_line(p: Placement) -> String {
    match p {
        Placement::No(line) => line,
        other => panic!("expected no, got {other:?}"),
    }
}

// --- #1848 Placing a sandbox as a cycle is placed ---------------------------

#[tokio::test]
async fn a_sandbox_is_placed_where_the_pool_has_room() {
    let line = Line::of(&["acme", "beta"], 4);
    let mut rescues = Rescues::default();
    let p = place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    let Placement::Placed(placed) = p else {
        panic!("placed: {p:?}");
    };
    assert_eq!(placed.name, "p-alice");
    assert!(placed.new);
    assert_eq!(placed.rescue, None);
    assert_eq!(line.get("acme").running(), ["alice"]);
}

#[tokio::test]
async fn a_full_pool_is_a_wait_with_a_line_that_says_so() {
    let line = Line::of(&["acme", "beta"], 4);
    line.get("acme").cycles(2);
    line.get("beta").cycles(1);
    let mut rescues = Rescues::default();
    let Placement::Placed(_) = place_on(&line, 4, "beta", &bob(), &mut rescues).await else {
        panic!("bob takes the last place");
    };
    let said = wait_line(place_on(&line, 4, "acme", &alice(), &mut rescues).await);
    assert_eq!(
        said,
        "The pool is full: 3 cycles and 1 sandbox take its 4 places. \
         Your sandbox on acme starts when one is free."
    );
    assert!(line.get("acme").running().is_empty(), "nothing started");
}

#[tokio::test]
async fn a_sandbox_that_runs_takes_a_new_token_even_in_a_full_pool() {
    let line = Line::of(&["acme"], 4);
    let mut rescues = Rescues::default();
    place_on(&line, 1, "acme", &alice(), &mut rescues).await;
    let again = b"token-of-alice-2";
    line.get("acme").person("alice", again);
    let person = Person {
        token: again,
        ..alice()
    };
    let Placement::Placed(p) = place_on(&line, 1, "acme", &person, &mut rescues).await else {
        panic!("the running sandbox is the person's");
    };
    assert!(!p.new);
    assert_eq!(line.get("acme").token_of("alice").unwrap(), again);
}

#[tokio::test]
async fn the_factory_s_own_full_machine_is_a_wait_too() {
    let line = Line::of(&["acme"], 1);
    let mut rescues = Rescues::default();
    place_on(&line, 8, "acme", &bob(), &mut rescues).await;
    let said = wait_line(place_on(&line, 8, "acme", &alice(), &mut rescues).await);
    assert_eq!(
        said,
        "acme's machine has no room for another sandbox now. \
         Your sandbox starts when one is free."
    );
}

#[tokio::test]
async fn a_login_being_saved_waits_for_it() {
    let line = Line::of(&["acme"], 2);
    line.get("acme").ending("alice", true);
    let said = wait_line(place_on(&line, 4, "acme", &alice(), &mut Rescues::default()).await);
    assert_eq!(
        said,
        "Your last sandbox on acme is being saved. Try again in a minute."
    );
}

#[tokio::test]
async fn a_factory_with_no_sessions_places_none() {
    let line = Line(BTreeMap::from([(
        "acme".to_owned(),
        FakeFactory::without_sessions(t0()),
    )]));
    let said = no_line(place_on(&line, 4, "acme", &alice(), &mut Rescues::default()).await);
    assert_eq!(said, "acme runs a tehas with no sandboxes yet.");
    let calls = line.get("acme").calls();
    assert!(
        calls.iter().all(|c| c.args[0] != "session"),
        "nothing started"
    );
}

#[tokio::test]
async fn a_factory_the_pool_does_not_hold_has_no_place() {
    let line = Line::of(&["acme"], 2);
    let said = no_line(place_on(&line, 4, "other", &alice(), &mut Rescues::default()).await);
    assert_eq!(said, "other is in no pool of this industry.");
}

/// A factory that could not read all of its cycles may run more than it lists, so the pool may be
/// full.
#[tokio::test]
async fn a_pool_with_cycles_unread_places_nothing() {
    let line = Line::of(&["acme"], 2);
    line.get("acme").lose_cycles();
    let r = place_on(&line, 4, "acme", &alice(), &mut Rescues::default()).await;
    assert_eq!(
        wait_line(r),
        "The room in acme's pool cannot be read now: acme did not say all of its cycles."
    );
    let calls = line.get("acme").calls();
    assert!(calls.iter().all(|c| c.args[0] != "session"));
}

#[tokio::test]
async fn a_pool_that_cannot_be_read_places_nothing() {
    let line = Line::of(&["acme"], 2);
    let members = vec!["acme".to_owned(), "gone".to_owned()];
    let r = Room {
        pool: pool(4),
        members: &members,
        disk_held: None,
    };
    let said = wait_line(place(&line, &r, "acme", &alice(), &mut Rescues::default()).await);
    assert_eq!(
        said,
        "The room in acme's pool cannot be read now: gone did not answer."
    );
    assert!(line.get("acme").running().is_empty());
}

#[tokio::test]
async fn a_disk_hold_places_nothing() {
    let line = Line::of(&["acme"], 2);
    let members = line.members();
    for (hold, want) in [
        (
            DiskHold::Full,
            "The host's disk is over its hold line: nothing new starts until it is freed.",
        ),
        (
            DiskHold::Silent,
            "The host's disk guard has stopped reporting: nothing new starts until it reports again.",
        ),
        (
            DiskHold::Unread,
            "How full the host's disk is could not be read: nothing new starts until it is.",
        ),
    ] {
        let r = Room {
            pool: pool(4),
            members: &members,
            disk_held: Some(hold),
        };
        let said = wait_line(place(&line, &r, "acme", &alice(), &mut Rescues::default()).await);
        assert_eq!(said, want);
    }
}

#[tokio::test]
async fn another_account_s_token_is_refused() {
    let line = Line::of(&["acme"], 2);
    let person = Person {
        token: BOB,
        ..alice()
    };
    let said = no_line(place_on(&line, 4, "acme", &person, &mut Rescues::default()).await);
    assert!(
        said.starts_with("acme refused the sandbox: exit 64"),
        "{said}"
    );
    assert!(!said.contains("token-of"), "{said}");
}

#[tokio::test]
async fn the_token_goes_on_standard_input_only() {
    let line = Line::of(&["acme"], 2);
    place_on(&line, 4, "acme", &alice(), &mut Rescues::default()).await;
    let f = line.get("acme");
    assert!(!f.argued(ALICE));
    let given: Vec<_> = f.calls().into_iter().filter_map(|c| c.input).collect();
    assert_eq!(given, [ALICE]);
}

// --- #1849 One rule for a sandbox's life ------------------------------------

#[test]
fn a_sandbox_lives_while_it_is_used() {
    let since = 0;
    let used = |last, busy| Use { last, busy };
    let idle = 8 * HOUR;
    assert_eq!(
        life(idle, since, used(None, false), 8 * HOUR - 1),
        Life::Lives
    );
    assert_eq!(life(idle, since, used(None, false), 8 * HOUR), Life::Idle);
    // Typing or output in any pane moves the clock.
    assert_eq!(
        life(idle, since, used(Some(5 * HOUR), false), 12 * HOUR),
        Life::Lives
    );
    assert_eq!(
        life(idle, since, used(Some(5 * HOUR), false), 13 * HOUR),
        Life::Idle
    );
    // An agent at work or blocked keeps it, attached or not.
    assert_eq!(life(idle, since, used(None, true), 40 * HOUR), Life::Lives);
    // A use before the start is the start; a clock that went back is now.
    assert_eq!(
        life(idle, 10 * HOUR, used(Some(HOUR), false), 17 * HOUR),
        Life::Lives
    );
    assert_eq!(
        life(idle, 10 * HOUR, used(None, false), 9 * HOUR),
        Life::Lives
    );
}

fn at(hours: i64) -> DateTime<Utc> {
    t0() + chrono::Duration::hours(hours)
}

async fn sweep_at(
    line: &Line,
    hours: i64,
    uses: &BTreeMap<String, Use>,
    rescues: &mut Rescues,
) -> Vec<(String, Outcome)> {
    let f = line.get("acme");
    f.at(at(hours));
    sweep(line, "acme", IDLE, uses, at(hours).timestamp(), rescues)
        .await
        .unwrap()
        .into_iter()
        .map(|s| (s.login, s.outcome))
        .collect()
}

#[tokio::test]
async fn an_idle_sandbox_is_saved_to_a_rescue_branch_and_removed() {
    let line = Line::of(&["acme"], 2);
    let mut rescues = Rescues::default();
    place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    place_on(&line, 4, "acme", &bob(), &mut rescues).await;
    line.get("acme").work(
        "alice",
        Work {
            changes: 3,
            unpushed: vec!["fix-login".to_owned()],
            ..Work::default()
        },
    );
    let uses = BTreeMap::from([(
        "bob".to_owned(),
        Use {
            last: Some(at(6).timestamp()),
            busy: false,
        },
    )]);
    assert!(sweep_at(&line, 7, &uses, &mut rescues).await.is_empty());
    let swept = sweep_at(&line, 8, &uses, &mut rescues).await;
    let rescue = Rescue {
        branch: "sandbox/alice/2026-12-04".to_owned(),
        pushed: vec![
            "sandbox/alice/2026-12-04".to_owned(),
            "fix-login".to_owned(),
        ],
    };
    assert_eq!(
        swept,
        [("alice".to_owned(), Outcome::Saved(Some(rescue.clone())))]
    );
    assert_eq!(line.get("acme").running(), ["bob"]);

    // The next login starts a fresh sandbox and names the rescue branch.
    let Placement::Placed(p) = place_on(&line, 4, "acme", &alice(), &mut rescues).await else {
        panic!("placed");
    };
    assert!(p.new);
    assert_eq!(p.rescue, Some(rescue));
    let Placement::Placed(p) = place_on(&line, 4, "acme", &alice(), &mut rescues).await else {
        panic!("placed");
    };
    assert_eq!(p.rescue, None, "named once");
}

#[tokio::test]
async fn a_clean_idle_sandbox_is_removed_with_no_rescue() {
    let line = Line::of(&["acme"], 2);
    let mut rescues = Rescues::default();
    place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    let swept = sweep_at(&line, 9, &BTreeMap::new(), &mut rescues).await;
    assert_eq!(swept, [("alice".to_owned(), Outcome::Saved(None))]);
    assert!(line.get("acme").running().is_empty());
    let Placement::Placed(p) = place_on(&line, 4, "acme", &alice(), &mut rescues).await else {
        panic!("placed");
    };
    assert_eq!(p.rescue, None);
}

#[tokio::test]
async fn a_busy_agent_keeps_a_detached_sandbox() {
    let line = Line::of(&["acme"], 2);
    let mut rescues = Rescues::default();
    place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    let uses = BTreeMap::from([(
        "alice".to_owned(),
        Use {
            last: None,
            busy: true,
        },
    )]);
    assert!(sweep_at(&line, 30, &uses, &mut rescues).await.is_empty());
    assert_eq!(line.get("acme").running(), ["alice"]);
}

#[tokio::test]
async fn a_save_that_fails_keeps_the_sandbox_until_the_token_is_new() {
    let line = Line::of(&["acme"], 2);
    let mut rescues = Rescues::default();
    place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    line.get("acme").work(
        "alice",
        Work {
            stashes: 1,
            ..Work::default()
        },
    );
    line.get("acme").expire(ALICE);
    let swept = sweep_at(&line, 9, &BTreeMap::new(), &mut rescues).await;
    assert!(matches!(swept.as_slice(), [(l, Outcome::Kept(_))] if l == "alice"));
    assert_eq!(line.get("acme").running(), ["alice"], "nothing removed");

    // The token is rewritten (the front door's, #1847) and the next sweep saves.
    let f = factory_api::factory::Factory::new(&line, "acme");
    f.session_token("p-alice", b"token-of-alice-2")
        .await
        .unwrap();
    let swept = sweep_at(&line, 9, &BTreeMap::new(), &mut rescues).await;
    assert!(matches!(swept.as_slice(), [(_, Outcome::Saved(Some(_)))]));
    assert!(!line.get("acme").argued(ALICE));
}

#[tokio::test]
async fn a_sweep_of_a_factory_that_does_not_answer_removes_nothing() {
    let line = Line::of(&["acme"], 2);
    let e = sweep(
        &line,
        "gone",
        IDLE,
        &BTreeMap::new(),
        at(9).timestamp(),
        &mut Rescues::default(),
    )
    .await
    .unwrap_err();
    assert!(e.ends_with("no such machine"), "{e}");
}

#[test]
fn rescues_are_kept_by_factory_and_login_and_taken_once() {
    let mut r = Rescues::default();
    let rescue = Rescue {
        branch: "sandbox/alice/2026-12-04".to_owned(),
        pushed: vec!["sandbox/alice/2026-12-04".to_owned()],
    };
    r.keep("acme", "alice", rescue.clone());
    assert_eq!(r.take("beta", "alice"), None);
    assert_eq!(r.take("acme", "bob"), None);
    let json = serde_json::to_string(&r).unwrap();
    let mut back: Rescues = serde_json::from_str(&json).unwrap();
    assert_eq!(back.take("acme", "alice"), Some(rescue));
    assert_eq!(back.take("acme", "alice"), None);
}

#[tokio::test]
async fn the_loop_counts_a_factory_s_sandboxes_from_its_status() {
    use industry_loop::control::{Answer, observe};
    let line = Line::of(&["acme"], 4);
    line.get("acme").cycles(1);
    let mut rescues = Rescues::default();
    place_on(&line, 4, "acme", &alice(), &mut rescues).await;
    place_on(&line, 4, "acme", &bob(), &mut rescues).await;
    let h = factory_api::factory::Factory::new(&line, "acme");
    let s = h.status_read().await.unwrap();
    let f = observe(
        "acme",
        decision::Priority::Normal,
        Answer::Status(&s),
        0,
        false,
    );
    assert_eq!((f.running, f.sandboxes), (1, 2));
    let silent = observe("acme", decision::Priority::Normal, Answer::None, 1, false);
    assert_eq!(silent.sandboxes, 0, "the loop sets the last count known");
}
