//! The liveness check: each failure is found, fails closed, and is said once
//! when it starts and once when it ends.

use std::io;
use std::path::Path;
use std::sync::Mutex;

use industry::backend::Output;
use industry::liveness::{
    ALERTS_KEPT, ANSWER_MAX, Beat, FactoryReading, Probe, Reading, State, Verdict, gather, parts,
    step, verdicts,
};
use testing::TestDir;

/// What workshop's session writes; `crates/workshop/tests` checks the writer
/// against the same file.
const BEAT: &str = include_str!("../../workshop/tests/fixtures/liveness-beat.json");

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

fn reading(services: [bool; 2], beat: String) -> Reading {
    Reading {
        services: services.iter().map(|s| Ok(*s)).collect(),
        factories: vec![FactoryReading {
            name: "acme-web".to_owned(),
            max_age: Ok(MAX),
            beat: Ok(beat),
        }],
    }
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
    let v = verdicts(&reading([true, true], beat(T, Some(T + 60), None)), T + 120);
    let names: Vec<&str> = v.iter().map(|v| v.part.as_str()).collect();
    assert_eq!(
        names,
        ["workshop", "relay", "acme-web millwright", "acme-web chat"]
    );
    assert!(failing(&v).is_empty(), "{v:?}");
}

#[test]
fn a_service_down_fails() {
    let v = verdicts(&reading([false, true], beat(T, Some(T), None)), T + 10);
    assert_eq!(
        failing(&v),
        [("workshop", "industry-workshop.service is not active")]
    );
    let v = verdicts(&reading([true, false], beat(T, Some(T), None)), T + 10);
    assert_eq!(
        failing(&v),
        [("relay", "industry-workshop-relay.service is not active")]
    );
}

#[test]
fn a_pass_older_than_the_limit_fails() {
    let r = reading([true, true], beat(T, Some(T), None));
    assert!(failing(&verdicts(&r, T + MAX)).is_empty(), "at the limit");
    let v = verdicts(&r, T + MAX + 60);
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
    assert!(failing(&verdicts(&r, T + 600)).is_empty());
    let v = verdicts(&r, T + MAX + 1);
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
    assert!(failing(&verdicts(&r, T + 100 + ANSWER_MAX)).is_empty());
    let v = verdicts(&r, T + 100 + ANSWER_MAX + 60);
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
    let v = verdicts(&r, T);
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
        failing(&verdicts(&r, T)),
        [("acme-web millwright", "MW_PASS_MAX_AGE \"x\" is not")]
    );
    r.factories[0].beat = Err("its liveness file does not read: exit 1".to_owned());
    assert_eq!(failing(&verdicts(&r, T)).len(), 2);
}

#[test]
fn a_failure_is_said_once_and_its_end_once() {
    let mut state = State::default();
    let down = verdicts(&reading([false, true], beat(T, Some(T), None)), T);
    let up = verdicts(&reading([true, true], beat(T, Some(T), None)), T);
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
    let stale = |now| verdicts(&reading([true, true], beat(T, Some(T), None)), now);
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
    let down = verdicts(&reading([false, true], beat(T, Some(T), None)), T);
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
    let down = verdicts(&reading([false, true], beat(T, Some(T), None)), T);
    let up = verdicts(&reading([true, true], beat(T, Some(T), None)), T);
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
        industry::liveness::load(d.path()).unwrap(),
        State::default()
    );
    let mut state = State::default();
    let down = verdicts(&reading([false, true], beat(T, Some(T), None)), T);
    step(&mut state, &down, T);
    industry::save_liveness(d.path(), &state).unwrap();
    let mut again = industry::liveness::load(d.path()).unwrap();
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
    if workshop {
        let toml = repo.join("industry.toml");
        let mut text = std::fs::read_to_string(&toml).unwrap().replace(
            "\nservers = []\n",
            "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
        );
        text.push_str(
            "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
             app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\n\
             url = \"http://industry.example.org\"\n",
        );
        std::fs::write(&toml, text).unwrap();
        let factory = repo.join("factories/acme-web");
        std::fs::write(factory.join("millwright.env"), millwright_env).unwrap();
        let env = factory.join("instance.env");
        let mut text = std::fs::read_to_string(&env).unwrap();
        text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
        std::fs::write(&env, text).unwrap();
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
    assert_eq!(gather(&fake, &settings(&d, false, "")).await, None);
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
            ("systemctl is-active", out(3, "active\ninactive\n")),
            ("cat ", out(0, BEAT)),
        ],
        asked: Mutex::new(Vec::new()),
    };
    let r = gather(&fake, &s).await.unwrap();
    assert_eq!(r.services, [Ok(true), Ok(false)]);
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
                "is-active",
                "industry-workshop.service",
                "industry-workshop-relay.service"
            ],
            vec!["cat", "/var/lib/industry-workshop/liveness/acme-web.json"],
        ]
    );
    assert_eq!(
        industry::liveness::exec_args(&["cat".to_owned()]),
        ["exec", "workshop", "--", "cat"]
    );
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
                }),
            ),
        ],
        asked: Mutex::new(Vec::new()),
    };
    let r = gather(&fake, &s).await.unwrap();
    assert_eq!(r.services.len(), 2);
    assert!(r.services.iter().all(Result::is_err), "{:?}", r.services);
    assert_eq!(
        r.factories[0].beat,
        Err("its liveness file does not read: exit 1: cat: No such file or directory".to_owned())
    );
    assert_eq!(failing(&verdicts(&r, T)).len(), 4);
}

#[test]
fn status_shows_what_fails_and_for_how_long() {
    let mut state = State::default();
    let down = verdicts(&reading([false, true], beat(T, Some(T), None)), T);
    step(&mut state, &down, T);
    let snap = industry::status::Snapshot {
        at: T + 60,
        pools: Vec::new(),
        liveness: parts(&state, &down),
        alerts: state.alerts.clone(),
        features: Vec::new(),
        lines: Vec::new(),
        disk: None,
    };
    let text = industry::status::render(&snap, T + 90, None);
    assert!(
        text.contains("failing for 90 s: workshop: industry-workshop.service is not active"),
        "{text}"
    );
    let up = verdicts(&reading([true, true], beat(T, Some(T), None)), T);
    step(&mut state, &up, T + 120);
    let snap = industry::status::Snapshot {
        liveness: parts(&state, &up),
        ..snap
    };
    let text = industry::status::render(&snap, T + 150, None);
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
            "counts": { "can_start": 2, "needs_approval": 71, "waits": 0, "stuck": 3, "running": 1, "reserved": 0 },
            "oldest_approval": 16 * 86_400,
        },
        "shift": null,
        "feed": { "on": false, "from": "TEHAS_MILLWRIGHT_FEED unset in factories/acme-web/instance.env" },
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
        industry::line::gather(&fake, &settings(&d, false, ""))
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
    let lines = industry::line::gather(&fake, &s).await;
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
    let lines = industry::line::gather(&missing, &s).await;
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
    let lines = industry::line::gather(&foreign, &s).await;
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
    let record = industry::line::read("acme-web", &line_record("acme-web", T)).unwrap();
    let mut snap = industry::status::snapshot(&s, &industry::tick::Memory::default(), T);
    snap.lines = vec![industry::line::Line {
        factory: "acme-web".into(),
        record: Some(record),
        problem: None,
    }];
    let fresh = industry::status::render(&snap, T + 60, None);
    assert!(
        fresh.contains(
            "line: 2 can start, 71 need approval (oldest 16 days), 0 wait, 3 stuck, 1 running; \
             1 busy of 2 allowed; feed off; recorded 60 s ago"
        ),
        "{fresh}"
    );
    assert!(!fresh.contains("stale"), "{fresh}");
    let stale = industry::status::render(&snap, T + 901, None);
    assert!(stale.contains("recorded 15 min ago, stale"), "{stale}");
}
