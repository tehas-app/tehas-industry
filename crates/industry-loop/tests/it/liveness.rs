//! The liveness check: each failure is found, fails closed, and is said once
//! when it starts and once when it ends.

use std::io;
use std::path::Path;
use std::sync::Mutex;

use factory_api::factory::Output;
use industry_loop::{
    ALERTS_KEPT, ANSWER_MAX, FactoryReading, LivenessReading, PULL, Probe, RESTART_WINDOW,
    RESTARTS, Restarts, Service, State, Verdict, factory_alerts, liveness_gather, parts,
    pull_verdict, read_show, step, verdicts,
};
use testing::TestDir;
use wire::Beat;

/// What workshop's session writes; `crates/workshop/tests` checks the writer
/// against the same file.
const BEAT: &str = include_str!("../../../workshop/tests/fixtures/liveness-beat.json");

const T: i64 = 1_763_000_000;
const MAX: i64 = 1800;

fn beat(started: i64, pass: Option<i64>, waiting: Option<i64>) -> String {
    serde_json::to_string(&Beat {
        started,
        pass,
        waiting,
    })
    .unwrap()
}

fn reading(services: [bool; 2], beat: String) -> LivenessReading {
    LivenessReading {
        services: services
            .iter()
            .map(|s| {
                Ok(Service {
                    active: *s,
                    restarts: 0,
                })
            })
            .collect(),
        factories: vec![FactoryReading {
            name: "acme-web".to_owned(),
            max_age: Ok(MAX),
            beat: Ok(beat),
        }],
    }
}

/// The verdicts of one reading on its own, with no earlier reads.
fn judge(r: &LivenessReading, now: i64) -> Vec<Verdict> {
    verdicts(r, &mut Restarts::default(), now)
}

fn failing(v: &[Verdict]) -> Vec<(&str, &str)> {
    v.iter()
        .filter_map(|v| v.failing.as_deref().map(|f| (v.part.as_str(), f)))
        .collect()
}

#[test]
fn the_file_workshop_writes_reads() {
    let b: Beat = serde_json::from_str(BEAT).unwrap();
    assert_eq!(b.started, T);
    assert_eq!(b.pass, Some(T + 600));
    assert_eq!(b.waiting, None);
}

#[test]
fn all_working_is_no_failure() {
    let v = judge(&reading([true, true], beat(T, Some(T + 60), None)), T + 120);
    let names: Vec<&str> = v.iter().map(|v| v.part.as_str()).collect();
    assert_eq!(
        names,
        ["workshop", "relay", "acme-web millwright", "acme-web chat"]
    );
    assert!(failing(&v).is_empty(), "{v:?}");
}

#[test]
fn a_service_down_fails() {
    let v = judge(&reading([false, true], beat(T, Some(T), None)), T + 10);
    assert_eq!(
        failing(&v),
        [("workshop", "industry-workshop.service is not active")]
    );
    let v = judge(&reading([true, false], beat(T, Some(T), None)), T + 10);
    assert_eq!(
        failing(&v),
        [("relay", "industry-workshop-relay.service is not active")]
    );
}

#[test]
fn a_pass_older_than_the_limit_fails() {
    let r = reading([true, true], beat(T, Some(T), None));
    assert!(failing(&judge(&r, T + MAX)).is_empty(), "at the limit");
    let v = judge(&r, T + MAX + 60);
    assert_eq!(
        failing(&v),
        [(
            "acme-web millwright",
            "no pass finished for 31 min, more than MW_PASS_MAX_AGE, 30 min"
        )]
    );
    assert_eq!(v[2].factory.as_deref(), Some("acme-web"));
}

#[test]
fn with_no_pass_yet_the_age_counts_from_the_session_s_start() {
    let r = reading([true, true], beat(T, None, None));
    assert!(failing(&judge(&r, T + 600)).is_empty());
    let v = judge(&r, T + MAX + 1);
    assert_eq!(failing(&v)[0].0, "acme-web millwright");
    assert!(
        failing(&v)[0].1.contains("since its session started"),
        "{v:?}"
    );
}

#[test]
fn a_message_with_no_answer_fails_the_chat() {
    // Passes go on: pi works, and only the message waits.
    let r = reading(
        [true, true],
        beat(T, Some(T + 100 + ANSWER_MAX), Some(T + 100)),
    );
    assert!(failing(&judge(&r, T + 100 + ANSWER_MAX)).is_empty());
    let v = judge(&r, T + 100 + ANSWER_MAX + 60);
    assert_eq!(
        failing(&v),
        [(
            "acme-web chat",
            "a message has waited 31 min for an answer, more than 30 min"
        )]
    );
}

#[test]
fn what_cannot_be_read_fails() {
    let mut r = reading([true, true], "not json".to_owned());
    r.services = vec![Err("no answer in time".to_owned())];
    let v = judge(&r, T);
    let f = failing(&v);
    assert_eq!(f.len(), 4, "{f:?}");
    assert!(f[0].1.contains("no answer in time"), "{f:?}");
    assert!(f[1].1.starts_with("could not ask"), "{f:?}");
    assert!(
        f[2].1.starts_with("its liveness file does not read"),
        "{f:?}"
    );
    assert_eq!(f[2].1, f[3].1);

    let mut r = reading([true, true], beat(T, Some(T), None));
    r.factories[0].max_age = Err("MW_PASS_MAX_AGE \"x\" is not".to_owned());
    assert_eq!(
        failing(&judge(&r, T)),
        [("acme-web millwright", "MW_PASS_MAX_AGE \"x\" is not")]
    );
    r.factories[0].beat = Err("its liveness file does not read: exit 1".to_owned());
    assert_eq!(failing(&judge(&r, T)).len(), 2);
}

#[test]
fn a_failure_is_said_once_and_its_end_once() {
    let mut state = State::default();
    let down = judge(&reading([false, true], beat(T, Some(T), None)), T);
    let up = judge(&reading([true, true], beat(T, Some(T), None)), T);
    assert_eq!(
        step(&mut state, &down, T),
        ["workshop: failing: industry-workshop.service is not active"]
    );
    // Turn after turn, every 30 seconds, nothing more is said.
    for turn in 1..20 {
        assert!(step(&mut state, &down, T + 30 * turn).is_empty());
    }
    assert_eq!(state.failing["workshop"].since, T);
    let shown = parts(&state, &down);
    assert_eq!(shown[0].failing_since, Some(T));
    assert_eq!(shown[1].failing_since, None);
    assert_eq!(
        step(&mut state, &up, T + 600),
        ["workshop: working again after 10 min"]
    );
    assert!(step(&mut state, &up, T + 630).is_empty());
    assert!(state.failing.is_empty());
    let said: Vec<(bool, &str)> = state
        .alerts
        .iter()
        .map(|a| (a.failing, a.part.as_str()))
        .collect();
    assert_eq!(said, [(true, "workshop"), (false, "workshop")]);
}

#[test]
fn a_new_reason_for_the_same_failure_is_not_news() {
    let mut state = State::default();
    let stale = |now| judge(&reading([true, true], beat(T, Some(T), None)), now);
    assert_eq!(
        step(&mut state, &stale(T + MAX + 60), T + MAX + 60).len(),
        1
    );
    assert!(step(&mut state, &stale(T + MAX + 120), T + MAX + 120).is_empty());
    assert!(
        state.failing["acme-web millwright"].why.contains("32 min"),
        "the reason shown is the latest"
    );
}

#[test]
fn a_part_no_longer_checked_ends_its_failure() {
    let mut state = State::default();
    let down = judge(&reading([false, true], beat(T, Some(T), None)), T);
    step(&mut state, &down, T);
    assert_eq!(
        step(&mut state, &[], T + 30),
        ["workshop: no longer checked"]
    );
    assert!(state.failing.is_empty());
}

#[test]
fn only_the_latest_changes_are_kept() {
    let mut state = State::default();
    let down = judge(&reading([false, true], beat(T, Some(T), None)), T);
    let up = judge(&reading([true, true], beat(T, Some(T), None)), T);
    for turn in 0..ALERTS_KEPT {
        let t = T + 60 * i64::try_from(turn).unwrap();
        step(&mut state, &down, t);
        step(&mut state, &up, t + 30);
    }
    assert_eq!(state.alerts.len(), ALERTS_KEPT);
    assert!(!state.alerts.last().unwrap().failing);
}

#[test]
fn the_state_survives_a_restart_of_the_loop() {
    let d = TestDir::new("industry-liveness");
    assert_eq!(
        industry_loop::liveness_load(d.path()).unwrap(),
        State::default()
    );
    let mut state = State::default();
    let down = judge(&reading([false, true], beat(T, Some(T), None)), T);
    step(&mut state, &down, T);
    industry_loop::save_liveness(d.path(), &state).unwrap();
    let mut again = industry_loop::liveness_load(d.path()).unwrap();
    assert_eq!(again, state);
    assert!(step(&mut again, &down, T + 30).is_empty(), "not said again");
}

/// Answers each command in workshop's container from a list, and keeps what
/// was asked.
struct Fake {
    answers: Vec<(&'static str, io::Result<Output>)>,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Probe for Fake {
    fn state(&self) -> &str {
        "/var/lib/industry-workshop"
    }

    async fn exec(&self, args: &[String]) -> io::Result<Output> {
        self.asked.lock().unwrap().push(args.to_vec());
        let line = args.join(" ");
        match self
            .answers
            .iter()
            .find(|(start, _)| line.starts_with(start))
        {
            Some((_, Ok(out))) => Ok(out.clone()),
            Some((_, Err(e))) => Err(io::Error::new(e.kind(), e.to_string())),
            None => Ok(Output {
                status: Some(127),
                ..Output::default()
            }),
        }
    }
}

fn out(status: i32, stdout: &str) -> io::Result<Output> {
    Ok(Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: String::new(),
        stderr_bytes: 0,
    })
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// The example settings, with `[workshop]` for acme-web when `workshop`.
fn settings(d: &TestDir, workshop: bool, millwright_env: &str) -> settings::Settings {
    let repo = d.path().join("repo");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
    if workshop {
        let toml = repo.join("industry.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap().replace(
            "\nservers = []\n",
            "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
        );
        text.push_str(
            "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
             url = \"http://industry.tehas\"\n",
        );
        std::fs::write(&toml, text).unwrap();
        let factory = repo.join("factories/acme-web");
        std::fs::write(factory.join("millwright.env"), millwright_env).unwrap();
    }
    settings::load(&repo).unwrap()
}

#[tokio::test]
async fn without_workshop_nothing_is_asked() {
    let d = TestDir::new("industry-liveness");
    let fake = Fake {
        answers: Vec::new(),
        asked: Mutex::new(Vec::new()),
    };
    assert_eq!(liveness_gather(&fake, &settings(&d, false, "")).await, None);
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_services_and_each_factory_s_file_are_read_in_workshop_s_container() {
    let d = TestDir::new("industry-liveness");
    let s = settings(&d, true, "MW_FACTORY=acme-web\nMW_PASS_MINUTES=5\n");
    let fake = Fake {
        // `is-active` exits 3 when a unit is not active, and still prints
        // a word for each.
        answers: vec![
            (
                "systemctl show",
                out(
                    0,
                    "ActiveState=active\nNRestarts=0\n\nNRestarts=4\nActiveState=inactive\n",
                ),
            ),
            ("cat ", out(0, BEAT)),
        ],
        asked: Mutex::new(Vec::new()),
    };
    let r = liveness_gather(&fake, &s).await.unwrap();
    assert_eq!(
        r.services,
        [
            Ok(Service {
                active: true,
                restarts: 0
            }),
            Ok(Service {
                active: false,
                restarts: 4
            })
        ]
    );
    assert_eq!(r.factories.len(), 1);
    assert_eq!(r.factories[0].name, "acme-web");
    // Three of its own five-minute intervals.
    assert_eq!(r.factories[0].max_age, Ok(900));
    assert_eq!(r.factories[0].beat.as_deref(), Ok(BEAT));
    assert_eq!(
        *fake.asked.lock().unwrap(),
        [
            vec![
                "systemctl",
                "show",
                "--property=ActiveState,NRestarts",
                "industry-workshop.service",
                "industry-workshop-relay.service"
            ],
            vec!["cat", "/var/lib/industry-workshop/liveness/acme-web.json"],
        ]
    );
    // The check asks what systemd says of each unit, never who runs it: the
    // workshop's unit starts as root and becomes the workshop's user itself,
    // naming no User=, and this check reads it exactly as one that systemd
    // starts as a user.
    for asked in fake.asked.lock().unwrap().iter() {
        assert!(
            !asked.iter().any(|w| w.contains("User")),
            "the check asked who runs a unit: {asked:?}"
        );
    }
}

#[tokio::test]
async fn a_container_that_does_not_answer_fails_every_part() {
    let d = TestDir::new("industry-liveness");
    let s = settings(&d, true, "MW_FACTORY=acme-web\n");
    let fake = Fake {
        answers: vec![
            (
                "systemctl",
                Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time")),
            ),
            (
                "cat",
                Ok(Output {
                    status: Some(1),
                    stdout: Vec::new(),
                    stderr: "cat: No such file or directory".to_owned(),
                    stderr_bytes: 0,
                }),
            ),
        ],
        asked: Mutex::new(Vec::new()),
    };
    let r = liveness_gather(&fake, &s).await.unwrap();
    assert_eq!(r.services.len(), 2);
    assert!(r.services.iter().all(Result::is_err), "{:?}", r.services);
    assert_eq!(
        r.factories[0].beat,
        Err("its liveness file does not read: exit 1: cat: No such file or directory".to_owned())
    );
    assert_eq!(failing(&judge(&r, T)).len(), 4);
}

#[test]
fn status_shows_what_fails_and_for_how_long() {
    let mut state = State::default();
    let down = judge(&reading([false, true], beat(T, Some(T), None)), T);
    step(&mut state, &down, T);
    let snap = industry_loop::status::Snapshot {
        at: T + 60,
        pools: Vec::new(),
        liveness: parts(&state, &down),
        alerts: state.alerts.clone(),
        features: Vec::new(),
        lines: Vec::new(),
        disk: None,
        events: Vec::new(),
    };
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 90,
        None,
    );
    assert!(
        text.contains("failing for 90 s: workshop: industry-workshop.service is not active"),
        "{text}"
    );
    let up = judge(&reading([true, true], beat(T, Some(T), None)), T);
    step(&mut state, &up, T + 120);
    let snap = industry_loop::status::Snapshot {
        liveness: parts(&state, &up),
        ..snap
    };
    let text = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 150,
        None,
    );
    assert!(text.contains("workshop: all 4 parts working"), "{text}");
    assert!(!text.contains("failing for"), "{text}");
}

fn line_record(factory: &str, at: i64) -> String {
    serde_json::json!({
        "factory": factory,
        "at": at,
        "fresh_for": 900,
        "queue": {
            "read_at": at - 60,
            "slots": { "lanes": 3, "allowed": 2, "busy": 1 },
            "counts": { "can_start": 2, "needs_approval": 71, "waits": 0, "stuck": 3, "running": 1, "held": 0, "in_review": 0 },
            "oldest_approval": 16 * 86_400,
        },
        "shift": null,
    })
    .to_string()
}

#[tokio::test]
async fn without_workshop_no_line_record_is_asked_for() {
    let d = TestDir::new("industry-line");
    let fake = Fake {
        answers: Vec::new(),
        asked: Mutex::new(Vec::new()),
    };
    assert!(
        industry_loop::line_gather(&fake, &settings(&d, false, ""))
            .await
            .is_empty()
    );
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn each_factory_s_line_record_is_read_from_workshop_s_container() {
    let d = TestDir::new("industry-line");
    let s = settings(&d, true, "MW_FACTORY=acme-web\nMW_PASS_MINUTES=5\n");
    let fake = Fake {
        answers: vec![(
            "cat /var/lib/industry-workshop/line/acme-web.json",
            out(0, &line_record("acme-web", T)),
        )],
        asked: Mutex::new(Vec::new()),
    };
    let lines = industry_loop::line_gather(&fake, &s).await;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].factory, "acme-web");
    assert_eq!(lines[0].problem, None);
    let r = lines[0].record.as_ref().unwrap();
    assert_eq!(r.at, T);
    assert_eq!(r.queue.as_ref().unwrap().counts.needs_approval, 71);
}

#[tokio::test]
async fn a_missing_or_foreign_line_record_is_a_problem_not_a_record() {
    let d = TestDir::new("industry-line");
    let s = settings(&d, true, "MW_FACTORY=acme-web\nMW_PASS_MINUTES=5\n");
    let missing = Fake {
        answers: Vec::new(),
        asked: Mutex::new(Vec::new()),
    };
    let lines = industry_loop::line_gather(&missing, &s).await;
    assert_eq!(lines[0].record, None);
    assert!(
        lines[0]
            .problem
            .as_deref()
            .unwrap()
            .starts_with("no line record read"),
        "{lines:?}"
    );

    let foreign = Fake {
        answers: vec![("cat ", out(0, &line_record("other", T)))],
        asked: Mutex::new(Vec::new()),
    };
    let lines = industry_loop::line_gather(&foreign, &s).await;
    assert_eq!(lines[0].record, None);
    assert!(
        lines[0].problem.as_deref().unwrap().contains("\"other\""),
        "{lines:?}"
    );
}

#[test]
fn the_status_shows_each_factory_s_line_and_a_stale_one_as_stale() {
    let d = TestDir::new("industry-line");
    let s = settings(&d, true, "MW_FACTORY=acme-web\nMW_PASS_MINUTES=5\n");
    let record = industry_loop::read("acme-web", &line_record("acme-web", T)).unwrap();
    let mut snap = industry_loop::status::snapshot(&s, &industry_loop::tick::Memory::default(), T);
    snap.lines = vec![industry_loop::Line {
        factory: "acme-web".into(),
        record: Some(record),
        problem: None,
    }];
    let fresh = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 60,
        None,
    );
    assert!(
        fresh.contains(
            "line: 2 can start, 71 need approval (oldest 16 days), 0 wait, 3 stuck, 1 running; \
             1 busy of 2 allowed; recorded 60 s ago"
        ),
        "{fresh}"
    );
    assert!(!fresh.contains("stale"), "{fresh}");
    let stale = industry_loop::status::render(
        &industry_loop::status::View::new(snap.clone(), Vec::new()),
        T + 901,
        None,
    );
    assert!(stale.contains("recorded 15 min ago, stale"), "{stale}");
}

/// A reading of the workshop's service, active, at its `NRestarts`.
fn restarting(restarts: u32) -> LivenessReading {
    let mut r = reading([true, true], beat(T, Some(T), None));
    r.services[0] = Ok(Service {
        active: true,
        restarts,
    });
    r
}

#[test]
fn a_service_in_a_restart_loop_fails_though_it_reads_active() {
    // The incident: under Restart=always the service died about 35 s after
    // each start, so a turn every 30 s nearly always read it active.
    let mut seen = Restarts::default();
    let mut state = State::default();
    let mut said = Vec::new();
    let mut first_failing = None;
    for turn in 0..20 {
        let now = T + 30 * turn;
        let restarts = u32::try_from(30 * turn / 35).unwrap();
        let v = verdicts(&restarting(restarts), &mut seen, now);
        if first_failing.is_none() && !failing(&v).is_empty() {
            first_failing = Some(now - T);
        }
        said.extend(step(&mut state, &v, now));
    }
    let after = first_failing.expect("the loop is found");
    assert!(after <= 180, "found within a few minutes, not {after} s");
    assert_eq!(said.len(), 1, "said once: {said:?}");
    assert!(
        said[0].starts_with(
            "workshop: failing: industry-workshop.service is restarting: systemd restarted it"
        ),
        "{said:?}"
    );
    let why = &state.failing["workshop"].why;
    assert!(why.ends_with("times in 9 min"), "how often: {why}");
}

#[test]
fn a_restart_now_and_then_is_no_failure() {
    let mut seen = Restarts::default();
    // One restart every five minutes stays under the limit in any window.
    for turn in 0..60 {
        let now = T + 30 * turn;
        let restarts = u32::try_from(turn / 10).unwrap();
        let v = verdicts(&restarting(restarts), &mut seen, now);
        assert!(failing(&v).is_empty(), "turn {turn}: {v:?}");
    }
}

#[test]
fn a_restart_loop_that_ends_works_again_once_the_window_passes() {
    let mut seen = Restarts::default();
    let mut state = State::default();
    step(&mut state, &verdicts(&restarting(0), &mut seen, T), T);
    let v = verdicts(&restarting(RESTARTS), &mut seen, T + 60);
    assert_eq!(step(&mut state, &v, T + 60).len(), 1);
    // It stays up at that count: still failing while the restarts are in
    // the window, working once they leave it.
    let v = verdicts(&restarting(RESTARTS), &mut seen, T + RESTART_WINDOW);
    assert!(step(&mut state, &v, T + RESTART_WINDOW).is_empty());
    assert!(state.failing.contains_key("workshop"));
    let v = verdicts(&restarting(RESTARTS), &mut seen, T + RESTART_WINDOW + 61);
    assert_eq!(
        step(&mut state, &v, T + RESTART_WINDOW + 61),
        ["workshop: working again after 10 min"]
    );
}

#[test]
fn a_count_reset_by_a_start_by_hand_starts_over() {
    let mut seen = Restarts::default();
    verdicts(&restarting(40), &mut seen, T);
    let v = verdicts(&restarting(0), &mut seen, T + 30);
    assert!(failing(&v).is_empty(), "{v:?}");
    let v = verdicts(&restarting(2), &mut seen, T + 60);
    assert!(failing(&v).is_empty(), "{v:?}");
}

#[test]
fn an_inactive_service_says_so_before_its_restarts() {
    let mut seen = Restarts::default();
    verdicts(&restarting(0), &mut seen, T);
    let mut r = restarting(10);
    r.services[0] = Ok(Service {
        active: false,
        restarts: 10,
    });
    assert_eq!(
        failing(&verdicts(&r, &mut seen, T + 30)),
        [("workshop", "industry-workshop.service is not active")]
    );
}

#[test]
fn what_systemctl_show_prints_reads_or_fails() {
    let ok = read_show("ActiveState=active\nNRestarts=7\n\nActiveState=failed\nNRestarts=0\n");
    assert_eq!(
        ok,
        [
            Ok(Service {
                active: true,
                restarts: 7
            }),
            Ok(Service {
                active: false,
                restarts: 0
            })
        ]
    );
    let one = read_show("ActiveState=active\nNRestarts=7\n");
    assert!(one.iter().all(Result::is_err), "{one:?}");
    let old = read_show("ActiveState=active\n\nActiveState=active\nNRestarts=x\n");
    assert_eq!(
        old,
        [
            Err("systemctl show printed no NRestarts".to_owned()),
            Err("NRestarts \"x\" is not a count".to_owned())
        ]
    );
}

#[test]
fn a_state_of_an_older_loop_without_restarts_loads() {
    let d = TestDir::new("industry-liveness");
    std::fs::write(
        d.path().join(industry_loop::LIVENESS),
        r#"{"failing": {}, "alerts": []}"#,
    )
    .unwrap();
    assert_eq!(
        industry_loop::liveness_load(d.path()).unwrap(),
        State::default()
    );
}

#[test]
fn each_failure_is_an_alert_on_the_pages_it_affects() {
    let mut state = State::default();
    let mut r = reading([false, true], beat(T, Some(T), None));
    r.factories.push(FactoryReading {
        name: "acme-api".to_owned(),
        max_age: Ok(MAX),
        beat: Ok(beat(T, Some(T + MAX + 60), None)),
    });
    let v = judge(&r, T + MAX + 120);
    step(&mut state, &v, T + MAX + 120);
    let factories = ["acme-web".to_owned(), "acme-api".to_owned()];
    let page = |name: &str| (name != "gone").then(|| format!("https://{name}.example.org/"));
    let by = factory_alerts(&state, &factories, &factories, page);
    // The workshop's service is on both pages; acme-web's millwright on its
    // own alone.
    let api = &by["acme-api"];
    assert_eq!(api.len(), 1, "{api:?}");
    assert_eq!(api[0].kind.word(), "liveness");
    assert_eq!(
        api[0].text,
        "Industry's liveness check: workshop is failing: industry-workshop.service is not active."
    );
    assert_eq!(api[0].link, "https://acme-api.example.org/");
    assert_eq!(api[0].since, T + MAX + 120);
    let web = &by["acme-web"];
    assert_eq!(web.len(), 2, "{web:?}");
    assert!(
        web.iter()
            .any(|a| a.text.contains("acme-web millwright is failing"))
    );

    // As the host message the factory is sent: a kind it shows by its word.
    let id = industry_loop::alerts::message(&api[0]).id;
    assert!(id.starts_with("industry-liveness-"), "{id}");

    assert!(factory_alerts(&State::default(), &factories, &factories, page).is_empty());
}

/// The settings pull's refusal (tehas-app/tehas-industry#3458): a part that
/// fails while a refused commit is kept out, on the page of every factory
/// of the settings, not only those of `[workshop]`; that works again once
/// when the refusal is gone; and that a host whose pull refuses nothing
/// never shows.
#[test]
fn a_refused_settings_pull_fails_on_every_factory_page_until_it_is_gone() {
    let mut state = State::default();
    assert_eq!(pull_verdict(&state, Ok(None)), None, "nothing refused");

    let why = "the settings at 0123456789ab are refused, so fedcba987654 stays live: \
               industry.toml: bad"
        .to_owned();
    let v: Vec<Verdict> = pull_verdict(&state, Ok(Some(why.clone())))
        .into_iter()
        .collect();
    assert_eq!(
        v,
        [Verdict {
            part: PULL.to_owned(),
            factory: None,
            failing: Some(why.clone()),
        }]
    );
    let said = step(&mut state, &v, T);
    assert_eq!(said, [format!("settings pull: failing: {why}")]);
    let shown = parts(&state, &v);
    assert_eq!(shown[0].why.as_deref(), Some(why.as_str()));

    let workshop = ["acme-web".to_owned()];
    let all = ["acme-web".to_owned(), "acme-api".to_owned()];
    let page = |name: &str| Some(format!("https://{name}.example.org/"));
    let by = factory_alerts(&state, &workshop, &all, page);
    for name in &all {
        let alerts = &by[name];
        assert_eq!(alerts.len(), 1, "{name}: {alerts:?}");
        assert_eq!(
            alerts[0].text,
            format!("Industry's liveness check: settings pull is failing: {why}.")
        );
    }

    // A refusal that does not read fails it too, never read as none.
    let odd = pull_verdict(&state, Err("refused.json: EOF".to_owned())).unwrap();
    assert_eq!(
        odd.failing.as_deref(),
        Some("its refusal does not read: refused.json: EOF")
    );

    // Gone: working again, once, and then no part at all.
    let v: Vec<Verdict> = pull_verdict(&state, Ok(None)).into_iter().collect();
    assert_eq!(v.len(), 1);
    let said = step(&mut state, &v, T + 300);
    assert_eq!(said, ["settings pull: working again after 5 min"]);
    assert_eq!(pull_verdict(&state, Ok(None)), None);
    assert!(factory_alerts(&state, &workshop, &all, page).is_empty());
}
