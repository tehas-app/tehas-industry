//! The loop asks a factory for the refreshes `control::refresh` decides,
//! off the turn, against a fake backend. No real timeout is waited: the
//! slow case runs on tokio's paused clock.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use factory_api::factory::{Backend, Output};
use industry_loop::Read;
use industry_loop::UsageDb;
use industry_loop::control::{Closing, Open, Outcome};
use industry_loop::tick::{Memory, Saved, land_refreshes, send_refreshes, tick, wait_refreshes};
use serde_json::{Value, json};
use tehas_ports::{Mark, Mergeable, NotMergeable, State};

use crate::refresh::named;

const STATUS: &str = include_str!("../../../factory-api/tests/fixtures/status.json");
const T: i64 = 1_800_000_000;
const HEAD: &str = "abc1234def";

fn ok(text: String) -> Output {
    Output {
        status: Some(0),
        stdout: text.into_bytes(),
        stderr: String::new(),
        stderr_bytes: 0,
    }
}

fn exit(code: i32, stderr: &str) -> Output {
    Output {
        status: Some(code),
        stdout: Vec::new(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    }
}

fn api(features: &[&str]) -> String {
    json!({"api": 1, "tehas": "v0.29.0", "repo": "acme/acme-web", "features": features}).to_string()
}

const V029: &[&str] = &[
    "status",
    "limit",
    "start-order",
    "host-message",
    "host-message-health",
    "refresh-pr",
    "refresh-pr-starts",
    "host-start",
    "history",
    "mcp-dashboard-keys",
    "state-move",
    "clean",
    "disk",
    "cycle-writes",
    "settings-rules",
    "status-previews",
    "answer",
    "question",
];

/// One factory, `web`. Its refresh answers come from `answers` in turn,
/// then exit 0; with `slow`, a refresh never answers. A clone shares them,
/// as the asks run on a task of their own.
#[derive(Clone)]
struct Fake {
    api: String,
    answers: Arc<Mutex<VecDeque<Output>>>,
    slow: bool,
    /// The factory's `demand.refreshHold`.
    hold: Arc<Mutex<Option<String>>>,
    /// The start order its status shows, and the issues it says run.
    order: Arc<Mutex<Option<Value>>>,
    running: Arc<Mutex<Vec<u64>>>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn new(features: &[&str]) -> Fake {
        Fake {
            api: api(features),
            answers: Arc::new(Mutex::new(VecDeque::new())),
            slow: false,
            hold: Arc::new(Mutex::new(None)),
            order: Arc::new(Mutex::new(None)),
            running: Arc::new(Mutex::new(Vec::new())),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn answer(&self, out: Output) {
        self.answers.lock().unwrap().push_back(out);
    }

    /// The calls since the last take, in the order made.
    fn take(&self) -> Vec<String> {
        self.calls.lock().unwrap().drain(..).collect()
    }

    fn refreshes(&self) -> Vec<String> {
        self.take()
            .into_iter()
            .filter(|c| c.starts_with("refresh"))
            .collect()
    }
}

impl Backend for Fake {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        assert_eq!(factory, "web");
        self.calls.lock().unwrap().push(args.join(" "));
        let mut status: Value = serde_json::from_str(STATUS).unwrap();
        let running: Vec<Value> = self
            .running
            .lock()
            .unwrap()
            .iter()
            .map(|n| json!({"issue": n, "since": "2026-11-13T10:00:00Z"}))
            .collect();
        status["running"] = json!(running);
        if let Some(o) = self.order.lock().unwrap().clone() {
            status["order"] = o;
        }
        status["demand"]["waiting"] = json!(1);
        match self.hold.lock().unwrap().as_deref() {
            Some(h) => status["demand"]["refreshHold"] = json!(h),
            None => {
                status["demand"]
                    .as_object_mut()
                    .unwrap()
                    .remove("refreshHold");
            }
        }
        Ok(match (args[0].as_str(), args.get(1).map(String::as_str)) {
            ("api", _) => ok(self.api.clone()),
            ("status", _) => ok(status.to_string()),
            ("limit", Some("--json")) => ok(json!({"api": 1, "state": "none"}).to_string()),
            ("limit", _) => ok("{}".to_owned()),
            // The adapter read (#2506): refused here, as every released
            // factory refuses it under the plugins hold.
            ("plugin", _) => exit(78, "TEHAS_PLUGINS names no plugin"),
            (other, _) => panic!("unexpected tehas {other}"),
        })
    }

    async fn refresh(&self, factory: &str, pr: u64) -> io::Result<Output> {
        assert_eq!(factory, "web");
        self.calls
            .lock()
            .unwrap()
            .push(format!("refresh --pr {pr}"));
        if self.slow {
            tokio::time::sleep(Duration::from_secs(3_600)).await;
        }
        Ok(self
            .answers
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| exit(0, "")))
    }
}

/// The settings of one factory, `web`, with no `wip`.
fn settings() -> settings::Settings {
    let dir = testing::TestDir::new("refresh");
    let put = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put(
        "industry.toml",
        "[adapter]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\
         platform = \"git@github.com:acme/tehas.git\"\n\n[pool.main]\nceiling = 2\n\n\
         [size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n",
    );
    put(
        "factories/web/factory.toml",
        "tag = \"v0.29.0\"\npool = \"main\"\nsize = \"small\"\n",
    );
    put(
        "factories/web/instance.env",
        "TEHAS_REPO=acme/acme-web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
         PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n",
    );
    put(
        "factories/web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    settings::load(&dir).unwrap()
}

/// The bot's conflicting pull request `n`, closing issue `n`, at `head`.
fn pull(n: u64, head: &str) -> Open {
    named(Open {
        number: n,
        head_sha: head.to_owned(),
        branch: format!("feature/issue-{n}"),
        by_bot: true,
        cross_repo: false,
        draft: false,
        merge_state: Mergeable::No(NotMergeable::Conflict),
        marks: Vec::new(),
        labels: Default::default(),
        closes: vec![Closing {
            number: n,
            open: true,
            marks: vec![Mark::State(State::AwaitingMerge)],
            labels: Default::default(),
            paths: Vec::new(),
            spec: true,
        }],
        closes_read: true,
        files: Vec::new(),
        all_files: true,
    })
}

/// One turn at `now`, with a read of `pulls` made at the same time, as the
/// loop runs it with `--once`: the asks are sent and their answers kept.
async fn turn(fake: &Fake, m: &mut Memory, now: i64, pulls: Vec<Open>) -> Vec<String> {
    read(m, now, pulls);
    let s = settings();
    let mut log = tick(fake, &s, None, &UsageDb, m, now).await;
    send_refreshes(fake, m);
    wait_refreshes(m).await;
    log.extend(land_refreshes(&s, m));
    log
}

fn read(m: &mut Memory, now: i64, pulls: Vec<Open>) {
    let mut read = Read::new(now, Ok(0));
    read.pulls = pulls;
    m.reviews.insert("web".to_owned(), read);
}

fn outcome(m: &Memory, pr: u64) -> Option<&Outcome> {
    m.saved.refreshes.get("web")?.get(&pr).map(|r| &r.outcome)
}

/// A factory that lacks a refresh feature is not managed (#1041), so it is
/// not read for refreshes and never asked.
#[tokio::test]
async fn a_factory_without_the_refresh_features_is_never_asked() {
    let fake = Fake::new(&["status", "limit", "start-order", "refresh-pr"]);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert!(fake.refreshes().is_empty());
    assert!(m.managed_names().is_empty());
    assert!(m.saved.refreshes.is_empty());
}

/// A factory whose `tehas api` lists exactly the words of the vendored
/// kit's `api/features.txt`, and so neither plugin word, is managed: the
/// plugin words gate the plugin push alone (#1760, spec
/// `2026-12-07-plugin-page.md`, "What industry reads from a factory").
#[tokio::test]
async fn a_factory_of_the_kit_s_words_is_managed() {
    let words = factory_api::kit_words();
    assert!(!words.contains(&"plugin-fleet"));
    let fake = Fake::new(&words);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(m.managed_names(), BTreeSet::from(["web".to_owned()]));
}

#[tokio::test]
async fn each_head_is_asked_for_once_and_a_new_head_again() {
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    let log = turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert!(
        log.iter()
            .any(|l| l == "web: asked for the refresh of #1 at abc1234"),
        "{log:?}"
    );
    assert_eq!(m.managed_names(), BTreeSet::from(["web".to_owned()]));
    assert_eq!(outcome(&m, 1), Some(&Outcome::Asked));

    // The same head on the next read: nothing more.
    turn(&fake, &mut m, T + 120, vec![pull(1, HEAD)]).await;
    assert!(fake.refreshes().is_empty());

    // A turn with no new read decides nothing.
    tick(&fake, &settings(), None, &UsageDb, &mut m, T + 150).await;
    assert!(fake.refreshes().is_empty());

    // A new head is asked for again.
    turn(&fake, &mut m, T + 240, vec![pull(1, "fff0000")]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);

    // Closed: its record goes.
    turn(&fake, &mut m, T + 360, vec![]).await;
    assert!(m.saved.refreshes.is_empty());
}

#[tokio::test]
async fn a_restart_does_not_ask_again() {
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(fake.refreshes().len(), 1);

    let text = serde_json::to_string(&m.saved).unwrap();
    let saved: Saved = serde_json::from_str(&text).unwrap();
    let mut m = Memory::default();
    m.saved = saved;
    turn(&fake, &mut m, T + 120, vec![pull(1, HEAD)]).await;
    assert!(fake.refreshes().is_empty());
}

/// The object on standard output gives the reason of a decline, over the
/// line on standard error.
#[tokio::test]
async fn exit_3_takes_why_from_the_object() {
    let fake = Fake::new(V029);
    fake.answer(Output {
        status: Some(3),
        stdout: json!({"api": 1, "asked": false, "pr": 1, "issue": 7,
            "headSha": null, "why": "it does not conflict: GitHub says MERGEABLE"})
        .to_string()
        .into_bytes(),
        stderr: "tehas refresh: pull request #1 is not refreshed: it does not conflict".to_owned(),
        stderr_bytes: 0,
    });
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(
        outcome(&m, 1),
        Some(&Outcome::Declined {
            why: "it does not conflict: GitHub says MERGEABLE".to_owned()
        })
    );
}

#[tokio::test]
async fn exit_3_is_kept_as_declined() {
    let fake = Fake::new(V029);
    fake.answer(exit(
        3,
        "tehas refresh: pull request #1 is not refreshed: its issue is closed",
    ));
    let mut m = Memory::default();
    let log = turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(
        outcome(&m, 1),
        Some(&Outcome::Declined {
            why: "its issue is closed".to_owned()
        })
    );
    assert!(
        log.iter()
            .any(|l| l == "web: refresh of #1 at abc1234 declined: \"its issue is closed\""),
        "{log:?}"
    );
    assert_eq!(fake.refreshes().len(), 1);
    turn(&fake, &mut m, T + 120, vec![pull(1, HEAD)]).await;
    assert!(fake.refreshes().is_empty());
}

/// A factory of tehas 2.4 takes an ask for a pull request whose issue has no spec block and drops
/// it at its poll. Taken, it holds every issue with a path in common, again at each ask. So it is
/// not sent and is kept as declined, which holds nothing; the others of the turn are sent.
#[tokio::test]
async fn a_pull_request_whose_issue_has_no_spec_block_is_not_asked_of_a_lean_factory() {
    let bare = |n: u64| {
        let mut p = pull(n, HEAD);
        p.closes[0].spec = false;
        p
    };
    let lean: Vec<&str> = V029.iter().copied().chain(["lean"]).collect();
    let fake = Fake::new(&lean);
    let mut m = Memory::default();
    let log = turn(&fake, &mut m, T, vec![bare(1), pull(2, HEAD), bare(3)]).await;
    let calls = fake.take();
    assert!(
        !calls
            .iter()
            .any(|c| c == "refresh --pr 1" || c == "refresh --pr 3")
    );
    assert!(calls.iter().any(|c| c == "refresh --pr 2"), "{calls:?}");
    for n in [1, 3] {
        assert!(
            matches!(outcome(&m, n), Some(Outcome::Declined { why }) if why.contains("pi-spec v1")),
            "{:?}",
            outcome(&m, n)
        );
    }
    assert_eq!(outcome(&m, 2), Some(&Outcome::Asked));
    assert!(
        log.iter().any(|l| l.contains("#1 at abc1234 declined: ")),
        "{log:?}"
    );

    // The block came since: asked at the next time due.
    turn(&fake, &mut m, T + 660, vec![pull(1, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);

    // An older factory reads the whole text and is asked as before.
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![bare(1)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
}

/// Whether the factory needs the block is not guessed: with no answer nothing is sent, and the
/// ask is made again.
#[tokio::test]
async fn no_answer_to_what_the_factory_needs_sends_no_refresh() {
    let mut fake = Fake::new(V029);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![]).await;
    fake.take();
    fake.api = "no json".to_owned();
    let mut p = pull(1, HEAD);
    p.closes[0].spec = false;
    let log = turn(&fake, &mut m, T + 120, vec![p]).await;
    assert!(fake.refreshes().is_empty());
    assert!(
        log.iter()
            .any(|l| l.contains("refresh ask of #1 at abc1234 failed")),
        "{log:?}"
    );
}

#[tokio::test]
async fn exit_78_stops_the_asks_of_that_turn() {
    let fake = Fake::new(V029);
    fake.answer(exit(78, "instance settings are missing"));
    let mut m = Memory::default();
    let log = turn(&fake, &mut m, T, vec![pull(1, HEAD), pull(2, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert!(m.saved.refreshes.is_empty());
    let warned = |log: &[String]| {
        log.iter()
            .filter(|l| l.contains("refresh exits 78"))
            .count()
    };
    assert_eq!(warned(&log), 1, "{log:?}");

    // Asked again on the next read, and the same warning is not said twice.
    fake.answer(exit(78, "instance settings are missing"));
    let log = turn(&fake, &mut m, T + 120, vec![pull(1, HEAD), pull(2, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert_eq!(warned(&log), 0, "{log:?}");

    // Mended: both are asked for.
    turn(&fake, &mut m, T + 240, vec![pull(1, HEAD), pull(2, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1", "refresh --pr 2"]);
}

#[tokio::test]
async fn three_failed_asks_warn_once_and_ask_hourly_after() {
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    let mut warnings = Vec::new();
    for n in 0..3 {
        fake.answer(exit(1, "GitHub did not answer"));
        let log = turn(&fake, &mut m, T + 120 * n, vec![pull(1, HEAD)]).await;
        assert_eq!(fake.refreshes().len(), 1, "turn {n}");
        warnings.extend(log.into_iter().filter(|l| l.contains("tries failed")));
    }
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(matches!(
        outcome(&m, 1),
        Some(Outcome::Retry { times: 3, .. })
    ));
    // Not at the next read.
    turn(&fake, &mut m, T + 480, vec![pull(1, HEAD)]).await;
    assert!(fake.refreshes().is_empty());

    // An hour after the last try it is asked again, with no new warning.
    let last = T + 240;
    fake.answer(exit(1, "GitHub did not answer"));
    let log = turn(
        &fake,
        &mut m,
        last + industry_loop::control::RETRY_AFTER,
        vec![pull(1, HEAD)],
    )
    .await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert!(!log.iter().any(|l| l.contains("tries failed")), "{log:?}");

    // The machine is back: the ask is written.
    turn(
        &fake,
        &mut m,
        last + 2 * industry_loop::control::RETRY_AFTER,
        vec![pull(1, HEAD)],
    )
    .await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert_eq!(outcome(&m, 1), Some(&Outcome::Asked));
}

/// A decline for a reason that clears without a new head is asked again:
/// at once when the labels change, and after `RECHECK` when they do not.
#[tokio::test]
async fn a_decline_is_asked_again_when_its_reason_may_have_cleared() {
    // A cycle started after the read: the factory declines.
    let fake = Fake::new(V029);
    fake.answer(exit(
        3,
        "tehas refresh: pull request #1 is not refreshed: #1 carries tehas:running",
    ));
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![pull(1, HEAD)]).await;
    assert_eq!(fake.refreshes().len(), 1);
    assert!(matches!(outcome(&m, 1), Some(Outcome::Declined { .. })));

    // The next read sees it run, and asks nothing.
    let mut running = pull(1, HEAD);
    running.closes[0].marks.push(Mark::State(State::Running));
    running = named(running);
    turn(&fake, &mut m, T + 120, vec![running]).await;
    assert!(fake.refreshes().is_empty());

    // The cycle parked without a push: asked again at the same head.
    turn(&fake, &mut m, T + 240, vec![pull(1, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    assert_eq!(outcome(&m, 1), Some(&Outcome::Asked));

    // Nothing changed, but the record's time ran out.
    turn(
        &fake,
        &mut m,
        T + 240 + industry_loop::control::RECHECK,
        vec![pull(1, HEAD)],
    )
    .await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
}

/// A factory that sets no `wip` whose pull requests cannot be read says
/// once that no refresh is asked, and says when the asks resume.
#[tokio::test]
async fn an_unread_factory_says_no_refresh_is_asked() {
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![]).await;
    assert!(m.managed_names().contains("web"));

    let past = "120 open pull requests, more than one page of 100";
    let mut said = Vec::new();
    for n in 1..=2 {
        let now = T + 120 * n;
        m.reviews
            .insert("web".to_owned(), Read::new(now, Err(past.to_owned())));
        let log = tick(&fake, &settings(), None, &UsageDb, &mut m, now).await;
        said.extend(log.into_iter().filter(|l| l.contains("not read")));
    }
    assert_eq!(
        said,
        [format!(
            "web: pull requests not read: {past}; no refresh asked until they are"
        )]
    );
    assert!(fake.refreshes().is_empty());

    let log = turn(&fake, &mut m, T + 480, vec![pull(1, HEAD)]).await;
    assert!(
        log.iter()
            .any(|l| l == "web: pull requests read again; refreshes asked"),
        "{log:?}"
    );
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
}

/// The asks run off the turn: a machine that never answers delays no
/// turn and no limit, and no other asks are decided while they are out.
#[tokio::test(start_paused = true)]
async fn a_slow_runner_does_not_hold_the_limit_back() {
    let mut fake = Fake::new(V029);
    fake.slow = true;
    let s = settings();
    let mut m = Memory::default();
    let started = tokio::time::Instant::now();
    read(&mut m, T, vec![pull(1, HEAD), pull(2, HEAD)]);
    let mut log = tick(&fake, &s, None, &UsageDb, &mut m, T).await;
    send_refreshes(&fake, &mut m);
    assert!(m.sent.contains_key("web"));

    // The next turns go on while the ask is out. A new read decides
    // nothing more until it is back.
    tokio::time::sleep(Duration::from_secs(20)).await;
    read(
        &mut m,
        T + 20,
        vec![pull(1, HEAD), pull(2, HEAD), pull(3, HEAD)],
    );
    log.extend(tick(&fake, &s, None, &UsageDb, &mut m, T + 20).await);
    send_refreshes(&fake, &mut m);
    tokio::time::sleep(Duration::from_secs(40)).await;
    log.extend(tick(&fake, &s, None, &UsageDb, &mut m, T + 60).await);
    assert!(
        started.elapsed() < Duration::from_secs(61),
        "no turn waited on the ask"
    );
    let calls = fake.take();
    let limits = calls.iter().filter(|c| c.starts_with("limit set")).count();
    assert_eq!(
        limits, 2,
        "the limit was renewed while the ask was out: {calls:?}"
    );
    // The second ask is not sent once the bound has passed, and the one the
    // bound cut short is no answer, not a failed try.
    assert_eq!(calls.iter().filter(|c| c.starts_with("refresh")).count(), 1);
    assert_eq!(outcome(&m, 1), None, "{log:?}");
    assert_eq!(outcome(&m, 2), None);
    assert!(
        log.iter()
            .any(|l| l.contains("#1 at abc1234 had no answer")),
        "{log:?}"
    );
    // Back: the turn that kept the answers decides from the newest read.
    send_refreshes(&fake, &mut m);
    assert!(m.refresh_flight.is_some());
}

/// The asks leave the first one the backend's whole bound, which is over
/// tehas refresh's own 20 s on GitHub.
#[test]
fn the_asks_wait_out_one_whole_refresh() {
    assert!(factory_api::factory::REFRESH_TIMEOUT > Duration::from_secs(20));
    assert!(industry_loop::tick::REFRESH_WITHIN > factory_api::factory::REFRESH_TIMEOUT);
}

#[test]
fn an_old_saved_file_loads_with_no_refreshes() {
    let saved: Saved = serde_json::from_str(r#"{"pools": {}, "running": {}}"#).unwrap();
    assert_eq!(saved.refreshes, BTreeMap::new());
    assert!(!serde_json::to_string(&saved).unwrap().contains("refreshes"));
}

/// `industry status` shows each factory's asks, in its JSON and as one line
/// of text (#1042).
#[tokio::test]
async fn status_shows_the_asks() {
    let fake = Fake::new(V029);
    fake.answer(exit(
        3,
        "tehas refresh: pull request #50 is not refreshed: it does not conflict",
    ));
    fake.answer(exit(0, ""));
    fake.answer(exit(1, "GitHub did not answer"));
    let mut m = Memory::default();
    turn(
        &fake,
        &mut m,
        T,
        vec![pull(50, HEAD), pull(51, HEAD), pull(52, HEAD)],
    )
    .await;
    let snap = industry_loop::status::snapshot(&settings(), &m, T + 240);
    let web = &snap.pools[0].factories[0];
    let json = serde_json::to_value(web).unwrap();
    assert_eq!(
        json["refreshes"]["asks"],
        json!([
            {"pr": 50, "head_sha": HEAD, "since": T, "at": T, "outcome": "declined", "why": "it does not conflict"},
            {"pr": 51, "head_sha": HEAD, "since": T, "at": T, "outcome": "asked", "why": null},
            {"pr": 52, "head_sha": HEAD, "since": T, "at": T, "outcome": "retry", "why": "exit 1: it said \"GitHub did not answer\""}
        ])
    );
    assert_eq!(json["refreshes"]["hold"], Value::Null);
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 240,
        None,
    );
    assert!(
        text.contains(
            "refreshes: declined #50 at abc1234: \"it does not conflict\"; asked #51 at abc1234 4m ago; ask of #52 at abc1234 failed: exit 1: it said \"GitHub did not answer\""
        ),
        "{text}"
    );
    assert!(!text.contains("warning"), "{text}");
}

/// A `demand.refreshHold` shows at once, and once it lasts an hour status
/// warns of it: a request the factory's own scan wrote is never silent.
#[tokio::test]
async fn a_lasting_refresh_hold_warns_in_status() {
    let fake = Fake::new(V029);
    *fake.hold.lock().unwrap() = Some("refreshes are off on this host".to_owned());
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![]).await;
    let s = settings();
    let snap = industry_loop::status::snapshot(&s, &m, T);
    let hold = snap.pools[0].factories[0].refreshes.hold.clone().unwrap();
    assert_eq!(hold.text, "refreshes are off on this host");
    assert_eq!(hold.since, T);
    assert!(!hold.lasts);
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T,
        None,
    );
    assert!(
        text.contains("refreshes: held: \"refreshes are off on this host\""),
        "{text}"
    );
    assert!(!text.contains("warning"), "{text}");

    let later = T + industry_loop::control::HOLD_WARN_AFTER;
    turn(&fake, &mut m, later, vec![]).await;
    let snap = industry_loop::status::snapshot(&s, &m, later);
    assert!(
        snap.pools[0].factories[0]
            .refreshes
            .hold
            .as_ref()
            .unwrap()
            .lasts
    );
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        later,
        None,
    );
    assert!(
        text.contains(
            "warning: the factory has held a refresh for 1h: \"refreshes are off on this host\""
        ),
        "{text}"
    );

    // A restart keeps when it began.
    let saved: Saved = serde_json::from_str(&serde_json::to_string(&m.saved).unwrap()).unwrap();
    assert_eq!(saved.refresh_holds["web"].since, T);

    // Gone: so is the warning.
    *fake.hold.lock().unwrap() = None;
    turn(&fake, &mut m, later + 120, vec![]).await;
    let snap = industry_loop::status::snapshot(&s, &m, later + 120);
    assert_eq!(snap.pools[0].factories[0].refreshes.hold, None);
}

/// What a factory says of its hold is shown as one line of its own row.
#[tokio::test]
async fn a_refresh_hold_of_more_lines_adds_no_row() {
    let fake = Fake::new(V029);
    let row = "  other  up  running 3";
    *fake.hold.lock().unwrap() = Some(format!("off\n{row}\r\n{row}"));
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![]).await;
    let snap = industry_loop::status::snapshot(&settings(), &m, T);
    let text =
        industry_loop::status::render(&industry_loop::status::View::new(snap, Vec::new()), T, None);
    assert!(text.contains("refreshes: held: \"off "), "{text}");
    assert!(!text.lines().any(|l| l.starts_with(row)), "{text}");
}

/// #824, end to end: a pull request whose files meet an issue that runs or
/// that the start order lets start is not asked for, the log and status say
/// why, and it is asked for once nothing it meets may start.
#[tokio::test]
async fn a_refresh_meeting_running_or_ordered_work_is_held_and_said() {
    let fake = Fake::new(V029);
    *fake.order.lock().unwrap() =
        Some(json!({"state": "ok", "issues": [7], "only": true, "reason": "industry queue"}));
    *fake.running.lock().unwrap() = vec![8];
    let mut m = Memory::default();
    let p = Open {
        files: vec!["src/q.rs".to_owned()],
        ..pull(1, HEAD)
    };
    // The first turn learns the order and what runs; the read after it has
    // their bodies, as the loop asks for them.
    turn(&fake, &mut m, T, vec![]).await;
    assert_eq!(
        m.busy_issues()["web"],
        BTreeSet::from([7, 8]),
        "the bodies a read asks for"
    );
    fake.take();

    let with_bodies = |m: &mut Memory, now: i64, bodies: &[(u64, &str)]| {
        let r = m.reviews.get_mut("web").unwrap();
        assert_eq!(r.at, now);
        r.bodies = bodies
            .iter()
            .map(|(n, p)| (*n, vec![(*p).to_owned()]))
            .collect::<BTreeMap<_, _>>();
    };
    // #7 may start and names src/: held. #8 runs elsewhere.
    read(&mut m, T + 120, vec![p.clone()]);
    with_bodies(&mut m, T + 120, &[(7, "src/"), (8, "docs/")]);
    let s = settings();
    let log = tick(&fake, &s, None, &UsageDb, &mut m, T + 120).await;
    send_refreshes(&fake, &mut m);
    wait_refreshes(&mut m).await;
    assert!(fake.refreshes().is_empty());
    let why = "refresh of #1 held: it changes src/q.rs too, and #7: the start order lets it start";
    assert!(log.iter().any(|l| l == &format!("web: {why}")), "{log:?}");
    let snap = industry_loop::status::snapshot(&s, &m, T + 120);
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 120,
        None,
    );
    assert!(text.contains(&format!("refreshes: {why}")), "{text}");

    // #7 leaves the order and #8, which runs, meets it now.
    *fake.order.lock().unwrap() =
        Some(json!({"state": "ok", "issues": [], "only": true, "reason": "industry queue"}));
    tick(&fake, &s, None, &UsageDb, &mut m, T + 150).await;
    read(&mut m, T + 240, vec![p.clone()]);
    with_bodies(&mut m, T + 240, &[(8, "src/q.rs")]);
    let log = tick(&fake, &s, None, &UsageDb, &mut m, T + 240).await;
    assert!(
        log.iter()
            .any(|l| l == "web: refresh of #1 held: it changes src/q.rs too, and #8: it runs"),
        "{log:?}"
    );

    // #8 is done and nothing else may start: asked.
    *fake.running.lock().unwrap() = vec![];
    tick(&fake, &s, None, &UsageDb, &mut m, T + 270).await;
    fake.take();
    turn(&fake, &mut m, T + 360, vec![p.clone()]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 1"]);
    let snap = industry_loop::status::snapshot(&s, &m, T + 360);
    assert!(snap.pools[0].factories[0].refreshes.held.is_empty());
}

/// Without a start order any ready issue may start, so a pull request with
/// paths is held; one with none is asked for as before.
#[tokio::test]
async fn no_start_order_holds_a_refresh_with_paths() {
    let fake = Fake::new(V029);
    let mut m = Memory::default();
    let p = Open {
        files: vec!["src/q.rs".to_owned()],
        ..pull(1, HEAD)
    };
    let log = turn(&fake, &mut m, T, vec![p, pull(2, HEAD)]).await;
    assert_eq!(fake.refreshes(), ["refresh --pr 2"]);
    assert!(
        log.iter().any(|l| l
            == "web: refresh of #1 held: the factory holds no start order, so any ready issue may start"),
        "{log:?}"
    );
}

/// The workshop counts an ask as pending for two of the loop's rechecks, so
/// an ask the loop makes again while the pull request conflicts never lapses
/// between two of them.
#[test]
fn an_ask_holds_in_the_workshop_for_two_rechecks() {
    assert_eq!(
        wire::refreshes::ASKED_HOLDS,
        2 * industry_loop::control::RECHECK
    );
}

/// A start order in a state industry does not know says nothing of what may
/// start: it may not be in force, and then any ready issue may. So a pull
/// request with paths is held as with no order, even when it meets none of
/// the issues the order names.
#[tokio::test]
async fn a_start_order_in_an_unknown_state_holds_a_refresh_with_paths() {
    let fake = Fake::new(V029);
    *fake.order.lock().unwrap() =
        Some(json!({"state": "frozen", "issues": [7], "only": true, "reason": "industry queue"}));
    let mut m = Memory::default();
    let p = Open {
        files: vec!["src/q.rs".to_owned()],
        ..pull(1, HEAD)
    };
    turn(&fake, &mut m, T, vec![]).await;
    fake.take();
    read(&mut m, T + 120, vec![p]);
    m.reviews.get_mut("web").unwrap().bodies = BTreeMap::from([(7, vec!["docs/".to_owned()])]);
    let log = tick(&fake, &settings(), None, &UsageDb, &mut m, T + 120).await;
    send_refreshes(&fake, &mut m);
    wait_refreshes(&mut m).await;
    assert!(fake.refreshes().is_empty());
    assert!(
        log.iter().any(|l| l
            == "web: refresh of #1 held: the factory holds no start order, so any ready issue may start"),
        "{log:?}"
    );
}

/// What the factory says of a hold on its refreshes stands in quotes.
#[tokio::test]
async fn a_refresh_hold_names_no_step() {
    let fake = Fake::new(V029);
    let words = "off. Next: sudo sh /mnt/other";
    *fake.hold.lock().unwrap() = Some(words.to_owned());
    let mut m = Memory::default();
    turn(&fake, &mut m, T, vec![]).await;
    let later = T + industry_loop::control::HOLD_WARN_AFTER;
    turn(&fake, &mut m, later, vec![]).await;
    let snap = industry_loop::status::snapshot(&settings(), &m, later);
    let view = industry_loop::status::View::new(snap, Vec::new());
    let text = industry_loop::status::render(&view, later, None);
    let quoted = format!("\"{words}\"");
    assert_eq!(text.matches(words).count(), 2, "{text}");
    assert_eq!(text.matches(&quoted).count(), 2, "{text}");
}
