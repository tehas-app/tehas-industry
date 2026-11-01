//! The loop against a fake backend: what it asks each factory, what it
//! decides and which limits it sets.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use decision::Priority;
use industry::backend::{Backend, Incus, Output, first_line};
use industry::tick::{API_EVERY, Memory, Saved, tick};
use serde_json::{Value, json};
use settings::Settings;

const STATUS: &str = include_str!("../../factory-api/tests/fixtures/status.json");
const API: &str = include_str!("../../factory-api/tests/fixtures/api.json");

/// A factory as the fake backend answers for it.
#[derive(Clone)]
struct Machine {
    api: Output,
    status: Output,
    limit: Output,
}

fn ok(json: &Value) -> Output {
    Output {
        status: Some(0),
        stdout: json.to_string().into_bytes(),
        stderr: String::new(),
    }
}

fn failed(status: i32, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: Vec::new(),
        stderr: stderr.to_owned(),
    }
}

fn status(change: impl FnOnce(&mut Value)) -> Output {
    let mut v: Value = serde_json::from_str(STATUS).unwrap();
    // No cycle running and one issue waiting, so a factory wants one slot.
    v["running"] = json!([]);
    v["demand"]["waiting"] = json!(1);
    change(&mut v);
    ok(&v)
}

/// What `tehas status --json` does when the status is stale or `fail`: the
/// object on stdout, exit 1.
fn status_exit_1(change: impl FnOnce(&mut Value)) -> Output {
    Output {
        status: Some(1),
        ..status(change)
    }
}

fn machine() -> Machine {
    Machine {
        api: ok(&serde_json::from_str(API).unwrap()),
        status: status(|_| {}),
        limit: ok(&json!({})),
    }
}

#[derive(Default)]
struct Fake {
    machines: Mutex<BTreeMap<String, Machine>>,
    calls: Mutex<Vec<(String, Vec<String>)>>,
}

impl Fake {
    fn with(self, name: &str, m: Machine) -> Self {
        self.machines.lock().unwrap().insert(name.to_owned(), m);
        self
    }

    fn set(&self, name: &str, change: impl FnOnce(&mut Machine)) {
        change(self.machines.lock().unwrap().get_mut(name).unwrap());
    }

    /// The calls since the last take, as "factory: args".
    fn take(&self) -> Vec<String> {
        let mut calls: Vec<String> = self
            .calls
            .lock()
            .unwrap()
            .drain(..)
            .map(|(f, a)| format!("{f}: {}", a.join(" ")))
            .collect();
        calls.sort();
        calls
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .lock()
            .unwrap()
            .push((factory.to_owned(), args.to_vec()));
        let machines = self.machines.lock().unwrap();
        let Some(m) = machines.get(factory) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such container"));
        };
        Ok(match args[0].as_str() {
            "api" => m.api.clone(),
            "status" => m.status.clone(),
            "limit" => m.limit.clone(),
            other => panic!("unexpected tehas {other}"),
        })
    }
}

fn settings(ceiling: u32, factories: &[(&str, Priority)]) -> Settings {
    let pools = BTreeMap::from([(
        "main".to_owned(),
        settings::Pool {
            ceiling,
            max_wait: 86_400,
        },
    )]);
    let factories = factories
        .iter()
        .map(|(name, priority)| {
            (
                (*name).to_owned(),
                settings::Factory {
                    name: (*name).to_owned(),
                    dir: PathBuf::from(format!("factories/{name}")),
                    tag: "v0.8.0".to_owned(),
                    pool: "main".to_owned(),
                    size: "small".to_owned(),
                    priority: *priority,
                    machine: settings::FactoryMachine::default(),
                },
            )
        })
        .collect();
    Settings {
        backend: settings::Backend::Incus {
            user: "tehas".to_owned(),
            image: settings::IMAGE_DEFAULT.to_owned(),
            source: settings::Source::Checkout {
                platform: "/srv/tehas".to_owned(),
            },
        },
        pools,
        sizes: BTreeMap::new(),
        factories,
        gateway: None,
        millwright: None,
        chat: None,
        concierge: None,
    }
}

fn limit(cycles: u32, reason: &str) -> String {
    format!("limit set --cycles {cycles} --plan on --for 90 --reason industry: {reason}")
}

const T: i64 = 1_800_000_000;

#[tokio::test]
async fn priority_gets_the_slot_and_both_get_a_limit() {
    let fake = Fake::default()
        .with("high", machine())
        .with("normal", machine());
    let s = settings(1, &[("high", Priority::High), ("normal", Priority::Normal)]);
    let mut m = Memory::default();

    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(
        fake.take(),
        [
            "high: api --json".to_owned(),
            format!("high: {}", limit(1, "room given")),
            "high: status --json".to_owned(),
            "normal: api --json".to_owned(),
            format!("normal: {}", limit(0, "held for a higher-priority project")),
            "normal: status --json".to_owned(),
        ]
    );
    assert_eq!(
        log,
        [
            "high: 1 cycles, plan on, given",
            "normal: 0 cycles, plan on, held for priority"
        ]
    );
    assert_eq!(
        m.saved.running,
        BTreeMap::from([("high".into(), 0), ("normal".into(), 0)])
    );
    assert!(m.saved.pools["main"].factories.contains_key("normal"));
}

#[tokio::test]
async fn the_same_limit_is_refreshed_each_minute_not_each_turn() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    fake.take();

    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(log.is_empty(), "{log:?}");
    assert_eq!(fake.take(), ["a: status --json"], "api is asked once");

    tick(&fake, &s, &mut m, T + 60).await;
    assert_eq!(
        fake.take(),
        [
            "a: limit set --cycles 1 --plan on --for 90 --reason industry: room given",
            "a: status --json"
        ]
    );
}

#[tokio::test]
async fn a_factory_without_limit_is_not_managed_and_gets_no_limit() {
    let mut api: Value = serde_json::from_str(API).unwrap();
    api["features"] = json!(["status"]);
    let fake = Fake::default().with(
        "old",
        Machine {
            api: ok(&api),
            ..machine()
        },
    );
    let s = settings(1, &[("old", Priority::Normal)]);
    let mut m = Memory::default();

    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(fake.take(), ["old: api --json"], "no status, no limit");
    assert_eq!(
        log,
        [
            "old: not managed: the factory lacks \"limit\"",
            "old: 0 cycles, plan on, down"
        ]
    );

    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(log.is_empty(), "logged once: {log:?}");
    assert_eq!(fake.take(), ["old: api --json"], "asked again each turn");

    fake.set("old", |m| m.api = ok(&serde_json::from_str(API).unwrap()));
    tick(&fake, &s, &mut m, T + 60).await;
    assert_eq!(
        fake.take(),
        [
            "old: api --json",
            "old: limit set --cycles 1 --plan on --for 90 --reason industry: room given",
            "old: status --json"
        ],
        "managed once it has limit"
    );
}

#[tokio::test]
async fn a_factory_that_stops_answering_keeps_its_running_cycles_counted() {
    let fake = Fake::default()
        .with("busy", machine())
        .with("other", machine());
    fake.set("busy", |m| {
        m.status = status(|v| {
            v["running"] = json!([{"issue": 1, "since": "2026-10-17T11:20:00Z", "step": "review"}]);
        });
    });
    let s = settings(
        1,
        &[("busy", Priority::Normal), ("other", Priority::Normal)],
    );
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert_eq!(m.saved.running["busy"], 1);
    fake.take();

    fake.set("busy", |m| {
        m.status = failed(78, "tehas: instance.env is missing")
    });
    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(
        log.contains(&"busy: no status: exit 78: tehas: instance.env is missing".to_owned()),
        "{log:?}"
    );
    assert!(
        log.contains(&"busy: 1 cycles, plan on, down".to_owned()),
        "{log:?}"
    );
    assert_eq!(m.saved.running["busy"], 1, "still counted");
    assert!(
        !fake
            .take()
            .iter()
            .any(|c| c.starts_with("other: limit set --cycles 1")),
        "the busy factory's cycle still fills the pool"
    );

    let log = tick(&fake, &s, &mut m, T + 60).await;
    assert!(
        !log.iter().any(|l| l.contains("no status")),
        "logged once: {log:?}"
    );

    fake.set("busy", |m| m.status = status(|_| {}));
    let log = tick(&fake, &s, &mut m, T + 90).await;
    assert!(log.contains(&"busy: answers again".to_owned()), "{log:?}");
}

#[tokio::test]
async fn a_stale_factory_is_down() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.status = status(|v| v["stale"] = json!(true)));
    let s = settings(2, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(log, ["a: stale", "a: 0 cycles, plan on, down"]);
    assert!(fake.take().contains(
        &"a: limit set --cycles 0 --plan on --for 90 --reason industry: no fresh status from this factory"
            .to_owned()
    ));
}

#[tokio::test]
async fn a_stale_status_with_exit_1_is_stale_not_missing() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| {
        m.status = status_exit_1(|v| v["stale"] = json!(true))
    });
    let s = settings(2, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(log, ["a: stale", "a: 0 cycles, plan on, down"]);
}

#[tokio::test]
async fn a_failed_factory_answers_and_can_start_the_cycle_that_clears_it() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| {
        m.status = status_exit_1(|v| v["state"] = json!("fail"))
    });
    let s = settings(2, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(!log.iter().any(|l| l.contains("no status")), "{log:?}");
    assert!(
        log.contains(&"a: 1 cycles, plan on, given".to_owned()),
        "{log:?}"
    );
    assert!(
        fake.take()
            .iter()
            .any(|c| c.starts_with("a: limit set --cycles 1"))
    );
}

#[tokio::test]
async fn exit_1_without_a_status_is_still_no_status() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.status = failed(1, "tehas: no queue snapshot"));
    let s = settings(2, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        log.contains(&"a: no status: exit 1: tehas: no queue snapshot".to_owned()),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_drained_factory_is_left_alone_and_gives_up_its_slot() {
    let fake = Fake::default()
        .with("held", machine())
        .with("other", machine());
    fake.set("held", |m| {
        m.status = status(|v| {
            v["limit"] = json!({"state": "ok", "cycles": 0, "plan": false});
        });
    });
    let s = settings(1, &[("held", Priority::High), ("other", Priority::Low)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        log.contains(&"held: held until cleared, by a drain or a person; no limit sent".to_owned()),
        "{log:?}"
    );
    let calls = fake.take();
    assert!(
        !calls.iter().any(|c| c.starts_with("held: limit")),
        "the drain is not undone: {calls:?}"
    );
    assert!(
        calls.contains(&format!("other: {}", limit(1, "room given"))),
        "{calls:?}"
    );

    let log = tick(&fake, &s, &mut m, T + 90).await;
    assert!(
        !log.iter().any(|l| l.starts_with("held: held")),
        "logged once"
    );
    assert!(!fake.take().iter().any(|c| c.starts_with("held: limit")));
}

#[tokio::test]
async fn a_factory_whose_status_was_not_read_gets_no_limit() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.status = failed(1, "no answer in time"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert!(
        !fake.take().iter().any(|c| c.starts_with("a: limit")),
        "it may hold a drain; its last limit expires"
    );
}

#[tokio::test]
async fn a_limit_that_was_not_set_is_tried_again_next_turn() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.limit = failed(1, "tehas: limit: cannot write"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        log.contains(&"a: limit not set: exit 1: tehas: limit: cannot write".to_owned()),
        "{log:?}"
    );
    assert!(m.sent.is_empty());
    fake.take();

    fake.set("a", |m| m.limit = ok(&json!({})));
    tick(&fake, &s, &mut m, T + 30).await;
    assert!(fake.take().iter().any(|c| c.starts_with("a: limit set")));
    assert_eq!(m.sent["a"].at, T + 30);
}

#[tokio::test]
async fn no_container_is_no_answer() {
    let fake = Fake::default();
    let s = settings(1, &[("gone", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(
        log,
        [
            // A factory industry has never read is not made managed by a
            // failure to read it.
            "gone: no api answer: no such container",
            "gone: 0 cycles, plan on, down"
        ]
    );
}

#[tokio::test]
async fn a_factory_taken_out_of_the_settings_is_forgotten() {
    let fake = Fake::default().with("a", machine()).with("b", machine());
    let mut m = Memory::default();
    tick(
        &fake,
        &settings(2, &[("a", Priority::Normal), ("b", Priority::Normal)]),
        &mut m,
        T,
    )
    .await;
    tick(
        &fake,
        &settings(2, &[("a", Priority::Normal)]),
        &mut m,
        T + 30,
    )
    .await;
    assert!(!m.saved.running.contains_key("b"));
    assert!(!m.saved.pools["main"].factories.contains_key("b"));
    assert!(!m.sent.contains_key("b") && !m.managed.contains_key("b"));
}

// --- On disk ----------------------------------------------------------------

fn dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-loop-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[tokio::test]
async fn what_is_saved_comes_back() {
    let d = dir();
    assert_eq!(industry::load(&d).unwrap(), Saved::default(), "no file");
    let fake = Fake::default().with("a", machine());
    let mut m = Memory::default();
    tick(&fake, &settings(1, &[("a", Priority::Normal)]), &mut m, T).await;
    industry::save(&d, &m.saved).unwrap();
    assert_eq!(industry::load(&d).unwrap(), m.saved);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_malformed_saved_file_is_refused() {
    let d = dir();
    std::fs::write(d.join(industry::SAVED), "{not json").unwrap();
    let e = industry::load(&d).unwrap_err();
    assert!(e.contains("move it away"), "{e}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// A loop upgraded in place keeps the file its last run wrote, which says
/// nothing about what the factories run.
#[test]
fn a_saved_file_without_the_reports_loads() {
    let d = dir();
    std::fs::write(d.join(industry::SAVED), r#"{"pools":{},"running":{"a":1}}"#).unwrap();
    let saved = industry::load(&d).unwrap();
    assert_eq!(saved.running["a"], 1, "the held clocks survive");
    assert!(saved.installed.is_empty() && saved.asked.is_empty());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn only_one_loop_holds_the_lock() {
    let d = dir();
    let first = industry::lock(&d).unwrap();
    let e = industry::lock(&d).unwrap_err();
    assert!(e.contains("another loop holds"), "{e}");
    drop(first);
    industry::lock(&d).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

// --- incus ------------------------------------------------------------------

#[test]
fn incus_runs_tehas_as_the_factory_user_without_a_shell() {
    let incus = Incus {
        user: "tehas".to_owned(),
    };
    let args = incus.args(
        "acme-web",
        &["limit", "set", "--reason", "industry: room given; $(x)"].map(str::to_owned),
    );
    assert_eq!(
        args,
        [
            "exec",
            "acme-web",
            "--cwd",
            "/home/tehas",
            "--",
            "runuser",
            "-u",
            "tehas",
            "--",
            "/home/tehas/tehas/bin/tehas",
            "limit",
            "set",
            "--reason",
            "industry: room given; $(x)",
        ]
    );
}

#[test]
fn stderr_is_kept_to_its_first_line() {
    assert_eq!(first_line(b"\n  tehas: bad\nmore\n"), "tehas: bad");
    assert_eq!(first_line(&[b'x'; 500]).len(), 200);
    assert_eq!(first_line(b""), "");
}

// --- industry status --------------------------------------------------------

#[tokio::test]
async fn the_status_shows_each_factory_its_allowance_and_why() {
    let fake = Fake::default()
        .with("high", machine())
        .with("lowly", machine());
    fake.set("lowly", |m| m.status = failed(78, "tehas: no instance"));
    let s = settings(1, &[("high", Priority::High), ("lowly", Priority::Low)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    let snap = industry::status::snapshot(&s, &m, T);

    let high = &snap.pools[0].factories[0];
    assert_eq!(
        (
            high.name.as_str(),
            high.cycles,
            high.why.as_deref(),
            high.limit_at
        ),
        ("high", Some(1), Some("given"), Some(T))
    );
    let lowly = &snap.pools[0].factories[1];
    assert_eq!(lowly.why.as_deref(), Some("down"));
    assert_eq!(lowly.limit_at, None, "no status, no limit");

    assert_eq!(
        industry::status::render(&snap, T + 5, None),
        "last turn 5 s ago\n\
         pool main: 0 of 1 cycles running, max wait 86400 s\n\
         \x20 high   high    0 running  allowed 1, plan on: given\n\
         \x20 lowly  low     0 running  allowed 0, plan on: down\n\
         \x20        no status: exit 78: tehas: no instance"
    );
}

#[test]
fn an_old_snapshot_says_the_loop_may_have_stopped() {
    let snap = industry::status::Snapshot {
        at: T,
        pools: Vec::new(),
    };
    let text = industry::status::render(&snap, T + industry::status::STOPPED_AFTER + 1, None);
    assert!(text.contains("the loop may have stopped"), "{text}");
    assert!(
        !industry::status::render(&snap, T + 30, None).contains("stopped"),
        "no warning while the loop is within its periods"
    );
}

#[tokio::test]
async fn the_snapshot_is_saved_and_read_back() {
    let d = dir();
    assert!(
        industry::load_status(&d)
            .unwrap_err()
            .contains("has the loop run here"),
        "no file"
    );
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    let snap = industry::status::snapshot(&s, &m, T);
    industry::save_status(&d, &snap).unwrap();
    assert_eq!(industry::load_status(&d).unwrap(), snap);
    std::fs::remove_dir_all(&d).unwrap();
}

// --- What each factory runs -------------------------------------------------

/// `tehas api --json` reporting it runs `tag`.
fn api_at(tag: &str) -> Output {
    let mut v: Value = serde_json::from_str(API).unwrap();
    v["tehas"] = json!(tag);
    ok(&v)
}

/// The same from an untagged checkout install: no tag at all.
fn api_without_tag() -> Output {
    let mut v: Value = serde_json::from_str(API).unwrap();
    v.as_object_mut().unwrap().remove("tehas");
    ok(&v)
}

const DRIFT: &str =
    "a: last reported running v0.9.9, factory.toml says v0.8.0: industry factory upgrade a";

#[tokio::test]
async fn a_managed_factory_is_asked_what_it_runs_again_every_api_every() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert!(
        fake.take().contains(&"a: api --json".to_owned()),
        "asked when it is first managed"
    );

    tick(&fake, &s, &mut m, T + API_EVERY - 30).await;
    let calls = fake.take();
    assert!(
        !calls.iter().any(|c| c.starts_with("a: api")),
        "not before its time: {calls:?}"
    );

    tick(&fake, &s, &mut m, T + API_EVERY).await;
    assert!(
        fake.take().contains(&"a: api --json".to_owned()),
        "asked again once its answer is old"
    );
    assert_eq!(m.saved.asked["a"], T + API_EVERY);
}

#[tokio::test]
async fn a_factory_that_runs_another_tag_is_said_once() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("v0.9.9"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();

    let log = tick(&fake, &s, &mut m, T).await;
    assert!(log.contains(&DRIFT.to_owned()), "{log:?}");

    for at in [T + 30, T + API_EVERY, T + API_EVERY + 30] {
        let log = tick(&fake, &s, &mut m, at).await;
        assert!(!log.iter().any(|l| l.contains("v0.9.9")), "once: {log:?}");
    }
    assert_eq!(m.saved.installed["a"], "v0.9.9");
}

#[tokio::test]
async fn no_drift_is_said_when_the_tags_match() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        !log.iter().any(|l| l.contains("factory.toml says")),
        "{log:?}"
    );
    assert_eq!(m.saved.installed["a"], "v0.8.0");
}

#[tokio::test]
async fn a_factory_that_reports_no_tag_is_not_drift() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_without_tag());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        !log.iter().any(|l| l.contains("factory.toml says")),
        "{log:?}"
    );
    assert!(m.saved.installed.is_empty(), "nothing reported");
}

/// A report that is more than one line, or longer than 64 characters, would
/// forge a journal line and a row of `industry status`.
const FORGED: &str = "v0.9.9\na: 9 cycles, plan on, given";
const CANNOT_USE: &str = "a: reports a tag industry cannot use";

#[tokio::test]
async fn a_reported_tag_that_is_not_one_line_is_refused_and_said() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at(FORGED));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();

    let log = tick(&fake, &s, &mut m, T).await;
    assert_eq!(
        log.iter().filter(|l| l.as_str() == CANNOT_USE).count(),
        1,
        "said once: {log:?}"
    );
    assert!(
        !log.iter().any(|l| l.contains("factory.toml says")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|l| l.contains("9 cycles, plan on, given")),
        "the forged line is never logged: {log:?}"
    );
    assert!(m.saved.installed.is_empty(), "kept out of what is saved");

    let snap = industry::status::snapshot(&s, &m, T);
    assert_eq!(snap.pools[0].factories[0].installed, None);
    let text = industry::status::render(&snap, T, None);
    assert!(!text.contains("factory.toml says"), "{text}");
    assert!(!text.contains("9 cycles, plan on, given"), "{text}");
}

#[tokio::test]
async fn a_reported_tag_of_200_characters_is_refused() {
    let fake = Fake::default().with("a", machine());
    let long = "x".repeat(200);
    fake.set("a", |m| m.api = api_at(&long));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();

    let log = tick(&fake, &s, &mut m, T).await;
    assert!(log.contains(&CANNOT_USE.to_owned()), "{log:?}");
    assert!(
        !log.iter().any(|l| l.contains(&long)),
        "not stored: {log:?}"
    );
    assert!(m.saved.installed.is_empty(), "kept out of what is saved");

    let snap = industry::status::snapshot(&s, &m, T);
    assert_eq!(snap.pools[0].factories[0].installed, None);
    let text = industry::status::render(&snap, T, None);
    assert!(
        !text.contains(&long) && !text.contains("factory.toml says"),
        "{text}"
    );
}

#[tokio::test]
async fn a_reported_commit_is_kept_and_is_drift() {
    // A factory installed from a checkout reports a commit. It is not
    // refused for not being shaped like a release tag: the difference from
    // `factory.toml` is drift worth seeing.
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("cb6912ab"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(
        log.contains(
            &"a: last reported running cb6912ab, factory.toml says v0.8.0: industry factory upgrade a"
                .to_owned(),
        ),
        "{log:?}"
    );
    assert_eq!(m.saved.installed["a"], "cb6912ab");
}

#[tokio::test]
async fn what_a_factory_reports_survives_a_restart_and_a_silence() {
    let d = dir();
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("v0.9.9"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(log.contains(&DRIFT.to_owned()), "{log:?}");
    industry::save(&d, &m.saved).unwrap();
    assert_eq!(industry::load(&d).unwrap(), m.saved);

    // A loop that starts again knows what the factory last reported, and
    // says the drift again because it has not said it before.
    let mut again = Memory {
        saved: industry::load(&d).unwrap(),
        ..Memory::default()
    };
    let log = tick(&fake, &s, &mut again, T + 30).await;
    assert!(log.contains(&DRIFT.to_owned()), "{log:?}");

    // A factory that does not answer keeps its last reported tag, and
    // nothing new is said about it.
    fake.set("a", |m| m.api = failed(78, "tehas: no instance"));
    let log = tick(&fake, &s, &mut again, T + API_EVERY).await;
    assert_eq!(again.saved.installed["a"], "v0.9.9", "kept");
    assert!(!log.iter().any(|l| l.contains("v0.9.9")), "{log:?}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[tokio::test]
async fn the_status_says_a_factory_runs_another_tag_than_its_own() {
    let fake = Fake::default()
        .with("drifty", machine())
        .with("steady", machine());
    fake.set("drifty", |m| m.api = api_at("v0.9.9"));
    let s = settings(
        2,
        &[("drifty", Priority::Normal), ("steady", Priority::Normal)],
    );
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    let snap = industry::status::snapshot(&s, &m, T);
    let both = &snap.pools[0].factories;
    assert_eq!(
        (both[0].tag.as_str(), both[1].tag.as_str()),
        ("v0.8.0", "v0.8.0")
    );
    assert_eq!(both[0].installed.as_deref(), Some("v0.9.9"));
    assert_eq!(both[1].installed.as_deref(), Some("v0.8.0"));

    let text = industry::status::render(&snap, T, None);
    assert!(
        text.contains(
            "  last reported running v0.9.9, factory.toml says v0.8.0: industry factory upgrade drifty"
        ),
        "{text}"
    );
    assert_eq!(
        text.lines().count(),
        5,
        "the header, the pool, one line per factory, and the drift: {text}"
    );
}

// --- Being off its tag ------------------------------------------------------

#[tokio::test]
async fn a_factory_off_its_tag_is_asked_again_the_next_turn() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("v0.9.9"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert_eq!(m.saved.asked["a"], T);
    fake.take();

    // Well within API_EVERY: what the machine runs is what drift is about,
    // so it is asked again at once.
    tick(&fake, &s, &mut m, T + 30).await;
    assert!(
        fake.take().contains(&"a: api --json".to_owned()),
        "asked every turn while it is off its tag"
    );
    assert_eq!(m.saved.asked["a"], T + 30);
}

#[tokio::test]
async fn drift_is_said_no_more_the_turn_after_the_factory_reports_its_tag() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("v0.9.9"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(log.contains(&DRIFT.to_owned()), "{log:?}");

    // `industry factory upgrade a` has run: the machine now runs the tag its
    // factory.toml names.
    fake.set("a", |m| m.api = api_at("v0.8.0"));
    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(
        !log.iter().any(|l| l.contains("factory.toml says")),
        "no drift: {log:?}"
    );
    assert!(m.drift.is_empty(), "{:?}", m.drift);
    assert_eq!(m.saved.installed["a"], "v0.8.0");

    let snap = industry::status::snapshot(&s, &m, T + 30);
    assert_eq!(
        snap.pools[0].factories[0].installed.as_deref(),
        Some("v0.8.0")
    );
    let text = industry::status::render(&snap, T + 30, None);
    assert!(!text.contains("factory.toml says"), "{text}");
}

#[tokio::test]
async fn a_factory_at_its_tag_is_not_asked_again_before_api_every() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert_eq!(m.saved.installed["a"], "v0.8.0", "at its tag");
    fake.take();

    for at in [T + 30, T + 60, T + API_EVERY - 30] {
        tick(&fake, &s, &mut m, at).await;
        let calls = fake.take();
        assert!(
            !calls.iter().any(|c| c.starts_with("a: api")),
            "{at}: {calls:?}"
        );
    }

    tick(&fake, &s, &mut m, T + API_EVERY).await;
    assert!(
        fake.take().contains(&"a: api --json".to_owned()),
        "back on the API_EVERY cadence"
    );
}

#[tokio::test]
async fn a_factory_that_stops_reporting_a_tag_stops_being_drift() {
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_at("v0.9.9"));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    let log = tick(&fake, &s, &mut m, T).await;
    assert!(log.contains(&DRIFT.to_owned()), "{log:?}");
    fake.take();

    // `factory adopt` brought in a standalone tehas that answers `api
    // --json` with no tag: the tag it reported before is no more.
    fake.set("a", |m| m.api = api_without_tag());
    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(
        !log.iter().any(|l| l.contains("factory.toml says")),
        "{log:?}"
    );
    assert!(m.saved.installed.is_empty(), "the old report is gone");
    assert!(m.drift.is_empty(), "{:?}", m.drift);
    let snap = industry::status::snapshot(&s, &m, T + 30);
    assert_eq!(snap.pools[0].factories[0].installed, None);
    fake.take();

    // And it is asked on the API_EVERY cadence again, not every turn.
    tick(&fake, &s, &mut m, T + API_EVERY).await;
    let calls = fake.take();
    assert!(!calls.iter().any(|c| c.starts_with("a: api")), "{calls:?}");

    tick(&fake, &s, &mut m, T + 30 + API_EVERY).await;
    assert!(
        fake.take().contains(&"a: api --json".to_owned()),
        "asked again once its answer is old"
    );
}

// --- What a factory says about itself, and what it does not say -------------

/// `tehas api --json` answering with only these features.
fn api_with(features: &[&str]) -> Output {
    let mut v: Value = serde_json::from_str(API).unwrap();
    v["features"] = json!(features);
    ok(&v)
}

#[tokio::test]
async fn a_managed_factory_whose_api_call_fails_still_gets_its_limit() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert!(m.managed["a"]);
    fake.take();

    fake.set("a", |m| m.api = failed(78, "tehas: no instance"));
    let log = tick(&fake, &s, &mut m, T + API_EVERY).await;
    assert!(
        m.managed["a"],
        "the factory said nothing about what it can do"
    );
    let calls = fake.take();
    assert!(calls.contains(&"a: api --json".to_owned()), "{calls:?}");
    assert!(
        calls.contains(&format!("a: {}", limit(1, "room given"))),
        "its limit is still set, not left to expire: {calls:?}"
    );
    assert!(
        log.contains(&"a: no api answer: exit 78: tehas: no instance".to_owned()),
        "{log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.contains("no api answer")).count(),
        1,
        "said once: {log:?}"
    );
    assert!(
        !log.iter().any(|l| l.contains("answers again")),
        "not both in the same turn: {log:?}"
    );

    // Not said again, and cleared once its status answers again.
    let log = tick(&fake, &s, &mut m, T + API_EVERY + 30).await;
    assert!(
        !log.iter().any(|l| l.contains("no api answer")),
        "once while it lasts: {log:?}"
    );
    assert!(log.contains(&"a: answers again".to_owned()), "{log:?}");

    // And said again when the failure comes back.
    let log = tick(&fake, &s, &mut m, T + 2 * API_EVERY).await;
    assert!(m.managed["a"]);
    assert!(
        log.contains(&"a: no api answer: exit 78: tehas: no instance".to_owned()),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_managed_factory_that_stops_reporting_status_gets_no_limit() {
    let fake = Fake::default().with("a", machine());
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert!(m.managed["a"]);
    fake.take();

    // An answer that parses and refuses: the factory does not speak a feature
    // managing it needs.
    fake.set("a", |m| m.api = api_with(&["limit"]));
    let log = tick(&fake, &s, &mut m, T + API_EVERY).await;
    assert!(!m.managed["a"], "it said what it speaks");
    let calls = fake.take();
    assert!(calls.contains(&"a: api --json".to_owned()), "{calls:?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("a: status") || c.starts_with("a: limit")),
        "no status read and no limit sent: {calls:?}"
    );
    assert!(
        log.contains(&"a: not managed: the factory lacks \"status\"".to_owned()),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_factory_not_known_good_is_not_made_good_by_a_failure_to_read_it() {
    // It answered once and lacks `status` and `limit`, so industry does not
    // manage it. A later turn that reads nothing says nothing about that.
    let fake = Fake::default().with("a", machine());
    fake.set("a", |m| m.api = api_with(&["drain"]));
    let s = settings(1, &[("a", Priority::Normal)]);
    let mut m = Memory::default();
    tick(&fake, &s, &mut m, T).await;
    assert!(!m.managed["a"]);
    fake.take();

    fake.set("a", |m| m.api = failed(78, "tehas: no instance"));
    let log = tick(&fake, &s, &mut m, T + 30).await;
    assert!(!m.managed["a"], "a failure to read it is not an answer");
    let calls = fake.take();
    assert!(calls.contains(&"a: api --json".to_owned()), "{calls:?}");
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("a: status") || c.starts_with("a: limit")),
        "{calls:?}"
    );
    assert!(
        log.contains(&"a: no api answer: exit 78: tehas: no instance".to_owned()),
        "{log:?}"
    );
}
