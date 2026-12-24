//! A session with no store behind it: what it keeps goes through [`Keep`]
//! alone, here an in-memory one, and the parts of a session that need no
//! keeper at all (pi's environment, the lines a new pi is told).

use std::sync::Arc;
use std::time::Duration;

use redact::Known;
use testing::TestDir;
use tokio::sync::broadcast;
use workshop_sessions::{
    AppLogin, Input, Keep, KeptEnv, Kind, Line, RESUME_CUT, RESUME_LINE_MAX, RESUME_MAX, Reach,
    Schedule, Session, Spec, pi_args, pi_env, resume,
};

use super::support::{FACTORY, Kept, Mode, REPLY, dir, fake_pi, line, long_shift};

/// A session on `kept` with the fake pi.
fn start_on(dir: &TestDir, kept: Arc<Kept>) -> (Session, broadcast::Receiver<(String, i64)>) {
    start_on_program(dir, kept, fake_pi())
}

/// A session on `kept` with `program` in place of the fake pi.
fn start_on_program(
    dir: &TestDir,
    kept: Arc<Kept>,
    program: std::path::PathBuf,
) -> (Session, broadcast::Receiver<(String, i64)>) {
    start_told(dir, kept, program, Default::default())
}

/// The same, its pi told `logins`.
fn start_told(
    dir: &TestDir,
    kept: Arc<Kept>,
    program: std::path::PathBuf,
    logins: [AppLogin; 2],
) -> (Session, broadcast::Receiver<(String, i64)>) {
    let state = dir.path().join("state");
    let spec = Spec {
        factory: FACTORY.to_string(),
        program,
        args: pi_args(&state, "example-model"),
        env: vec![(
            "FAKE_PI_LOG".to_string(),
            dir.path().join("log").display().to_string(),
        )],
        state,
        skills: dir.path().join("skills"),
        scrub: Known::default(),
        passed: None,
        shell: None,
        pass_max_age: None,
        agent: None,
        logins,
    };
    let (notify, heard) = broadcast::channel(64);
    let session = Session::start(
        spec,
        KeptEnv::read(|k| std::env::var(k).ok()),
        kept,
        Schedule::default(),
        long_shift(),
        notify,
    );
    (session, heard)
}

/// Waits up to ten seconds for a reply kept in `kept`, the line announced
/// on `heard`.
async fn kept_reply(kept: &Kept, heard: &mut broadcast::Receiver<(String, i64)>) -> String {
    loop {
        let (factory, seq) = tokio::time::timeout(Duration::from_secs(10), heard.recv())
            .await
            .expect("no reply kept")
            .unwrap();
        assert_eq!(factory, FACTORY);
        let lines = kept.lines.lock().unwrap();
        let (f, line) = &lines[usize::try_from(seq - 1).unwrap()];
        assert_eq!(f, FACTORY);
        if line.kind == Kind::Millwright {
            return line.text.clone();
        }
    }
}

/// A session keeps what it says through [`Keep`] alone, so it runs on any
/// keeper, not only the store.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_keeps_through_keep_alone() {
    let dir = dir();
    let kept = Arc::new(Kept::default());
    let (session, mut heard) = start_on(&dir, kept.clone());
    session.input(Input::Admin("what does the shell say".into()));
    assert_eq!(kept_reply(&kept, &mut heard).await, REPLY);
    let shifts = kept.shifts.lock().unwrap();
    assert_eq!(shifts.len(), 1, "{shifts:?}");
    assert_eq!(shifts[0].0, FACTORY);
}

/// A keeper that refuses every call costs the lines, not the session: each
/// refused call is asked once, never again in a loop, and once the keeper
/// keeps again the next input is answered and kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_on_a_refusing_keep_answers_the_next_input() {
    let dir = dir();
    let kept = Arc::new(Kept::new(Mode::Refuses));
    let (session, mut heard) = start_on(&dir, kept.clone());
    session.input(Input::Admin("first".into()));
    let append_reply = format!("append {REPLY}");
    for _ in 0..200 {
        if kept.refused().contains(&append_reply) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let refused = kept.refused();
    assert!(refused.contains(&append_reply), "{refused:?}");
    assert!(refused.contains(&"open_shift".to_owned()), "{refused:?}");
    let mut seen = std::collections::BTreeSet::new();
    for call in refused.iter().filter(|c| c.starts_with("append ")) {
        assert!(seen.insert(call), "{call} asked twice: {refused:?}");
    }
    assert!(kept.lines.lock().unwrap().is_empty());
    kept.set(Mode::Keeps);
    session.input(Input::Admin("second".into()));
    assert_eq!(kept_reply(&kept, &mut heard).await, REPLY);
    // Only what came after the keeper kept again is kept: the refused
    // lines are not written later.
    let lines = kept.lines.lock().unwrap();
    assert_eq!(
        lines
            .iter()
            .filter(|(_, l)| l.kind == Kind::Millwright)
            .count(),
        1,
        "{lines:?}"
    );
}

/// A keeper whose `recent` gives nothing back leaves a session that still
/// answers: what pi is told it said is a start, not a need.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_on_a_keep_that_forgets_still_answers() {
    let dir = dir();
    let kept = Arc::new(Kept::new(Mode::Forgets));
    let (session, mut heard) = start_on(&dir, kept.clone());
    session.input(Input::Admin("what does the shell say".into()));
    assert_eq!(kept_reply(&kept, &mut heard).await, REPLY);
    session.input(Input::Admin("and again".into()));
    assert_eq!(kept_reply(&kept, &mut heard).await, REPLY);
}

/// Seconds since the epoch, which is what ages a waiting row out.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Polls `cond` every 50ms, and says what it was waiting for if a minute
/// passes.
async fn wait_for(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..1200 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no {what} within a minute");
}

/// A sender's message, stored and handed to the session as the page's
/// senders' messages come.
fn ask(kept: &Kept, session: &Session, text: &str) {
    let mut l = line(Kind::Sender, text);
    l.from = Some("work-session".into());
    let id = Keep::append(kept, FACTORY, &l).unwrap();
    session.input(Input::Sender {
        id,
        name: "work-session".into(),
        text: text.into(),
    });
}

/// The issues still held in the deck, oldest held first.
fn held_issues(kept: &Kept) -> Vec<u64> {
    let mut issues: Vec<u64> = kept
        .deck(FACTORY)
        .kept(now())
        .iter()
        .map(|r| r.issue)
        .collect();
    issues.sort();
    issues
}

/// A stored deck row that cannot be read is left as it is: the report
/// naming waits is dropped rather than recorded over an empty base, and
/// its rows come back with the next report once the deck reads again.
#[tokio::test(flavor = "multi_thread")]
async fn a_waits_row_that_cannot_be_read_is_left_as_it_is() {
    let dir = dir();
    let kept = Arc::new(Kept::default());
    // The administrator's open ask, held before anything goes wrong. The
    // fixture report names other issues, so a lost row shows in the deck.
    let mut held = workshop_sessions::Waits::default();
    held.record(vec![workshop_sessions::WaitRow {
        issue: 999,
        question: "Name the branch.".to_owned(),
        options: vec![],
        link: "o/r/issues/999".to_owned(),
        at: now(),
    }]);
    Keep::set_waits(&*kept, FACTORY, &held).unwrap();
    // The priming write is the test's own, not the session's.
    kept.clear_writes();
    // The stored row no longer reads.
    kept.poison_waits();
    // A pi that answers every prompt with the report the waits fixtures hold.
    let text = serde_json::to_string(include_str!("../fixtures/waits-report.md")).unwrap();
    let records = [
        r#"{"type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}"#
            .to_owned(),
        format!(
            r#"{{"type":"message_update","assistantMessageEvent":{{"type":"text_delta","delta":{text}}}}}"#
        ),
        r#"{"type":"agent_settled"}"#.to_owned(),
    ]
    .join("\n");
    let program = dir.path().join("reporting-pi");
    testing::write_exe(
        &program,
        &format!(
            "#!/usr/bin/env bash\nwhile read -r _; do\ncat <<'RECORDS'\n{records}\nRECORDS\ndone\n"
        ),
    );
    let (session, _heard) = start_on_program(&dir, kept.clone(), program);

    // The new agent's first turn reports waits, and the administrator's
    // question is answered with a second report. Both read the deck and
    // failed; their rows are lost, but the deck is not written over.
    let reports = |n| {
        let kept = kept.clone();
        move || {
            kept.lines
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, l)| l.text.contains("What waits:"))
                .count()
                >= n
        }
    };
    wait_for("the first report", reports(1)).await;
    ask(&kept, &session, "what waits");
    wait_for("the second report", reports(2)).await;
    let refused = kept.refused();
    assert!(
        refused.iter().all(|c| c == "waits") && !refused.is_empty(),
        "{refused:?}"
    );
    assert!(
        kept.written().is_empty(),
        "deck written over: {:?}",
        kept.written()
    );
    assert_eq!(
        held_issues(&kept),
        vec![999],
        "the unread deck was overwritten"
    );

    // The deck reads again: the dropped rows return with the next report,
    // beside the row the failed read left alone.
    kept.heal_waits();
    ask(&kept, &session, "what waits now");
    wait_for("a deck written after the heal", || {
        !kept.written().is_empty()
    })
    .await;
    assert_eq!(held_issues(&kept), vec![999, 1207, 1260]);
}

#[test]
fn pi_env_has_the_reach_and_no_secret() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        repo: "acme/acme-web".into(),
        backlog: None,
        components: None,
    };
    let env = pi_env(FACTORY, &reach);
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or_else(|| panic!("no {k} in {env:?}"))
    };
    assert_eq!(get("MW_FACTORY"), FACTORY);
    assert_eq!(get("MW_REACH"), "mcp");
    assert_eq!(get("MW_WATCHED"), "1");
    assert_eq!(get("MW_MCP_URL"), "https://acme-web.example.com/mcp");
    assert_eq!(
        get("MW_MCP_KEY_FILE"),
        d.path().join("acme-web.mcp-key").display().to_string()
    );
    assert_eq!(get("MW_REPO"), "acme/acme-web");
    // A backlog and components that are not set are not said as empty.
    let names = |env: &[(String, String)]| env.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    for name in ["MW_BACKLOG", "MW_COMPONENTS"] {
        assert!(!names(&env).iter().any(|n| n == name), "{name}");
    }
    // pi's bash tool and its read tool see all of this, and /proc/<pid>/environ
    // keeps it for pi's whole life: the keys are not here, only where they are.
    for (name, _) in &env {
        assert!(!name.contains("KEY") || name == "MW_MCP_KEY_FILE", "{name}");
    }
}

/// pi holds no login of the code host: no variable is one of a forge's
/// tools, and the one file named is the key of the factory's MCP server.
#[test]
fn pi_is_given_no_credential() {
    let key = std::path::PathBuf::from("/secrets/acme-web.mcp-key");
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: key.clone(),
        repo: "acme/acme-web".into(),
        backlog: None,
        components: None,
    };
    let env = pi_env(FACTORY, &reach);
    for (name, _) in &env {
        assert!(
            !name.starts_with("GH_") && !name.starts_with("GITHUB_"),
            "{name}"
        );
    }
    let files: Vec<&str> = env
        .iter()
        .map(|(_, v)| v.as_str())
        .filter(|v| v.starts_with('/'))
        .collect();
    assert_eq!(files, [key.to_str().unwrap()]);
}

#[test]
fn the_factorys_login_is_the_apps() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        repo: "acme/acme-web".into(),
        backlog: None,
        components: None,
    };
    let login = |env: Vec<(String, String)>| {
        env.into_iter()
            .find(|(k, _)| k == "MW_FACTORY_LOGIN")
            .map(|(_, v)| v)
    };
    // pi_env names no login: the app's, which serve gets from GitHub, is
    // added after.
    assert_eq!(login(pi_env(FACTORY, &reach)), None);
    // Serve adds the app's login for both, once GitHub has said it.
    let mut env = pi_env(FACTORY, &reach);
    env.extend(workshop_sessions::app_logins(
        "acme-industry[bot]",
        "acme-industry[bot]",
    ));
    assert_eq!(login(env.clone()).as_deref(), Some("acme-industry[bot]"));
    assert!(env.contains(&(
        "MW_MILLWRIGHT_LOGIN".to_owned(),
        "acme-industry[bot]".to_owned()
    )));
    // A factory with an app of its own opens its pull requests as that app;
    // the millwright is still industry's.
    let mut env = pi_env(FACTORY, &reach);
    env.extend(workshop_sessions::app_logins(
        "acme-industry[bot]",
        "acme-web-app[bot]",
    ));
    assert_eq!(login(env.clone()).as_deref(), Some("acme-web-app[bot]"));
    assert!(env.contains(&(
        "MW_MILLWRIGHT_LOGIN".to_owned(),
        "acme-industry[bot]".to_owned()
    )));
}

/// The App's login is kept as `<slug>[bot]`, whether the site said the
/// suffix or not, and never doubled; an empty login is not learned
/// (tehas-app/tehas-industry#3114).
#[test]
fn the_app_login_is_kept_with_the_apps_suffix() {
    for given in ["tehas-bot", "tehas-bot[bot]"] {
        let login = AppLogin::default();
        login.learn(given);
        assert_eq!(&*login, "tehas-bot[bot]", "learned from {given:?}");
    }
    let empty = AppLogin::default();
    empty.learn("");
    assert_eq!(&*empty, "", "an empty login is not learned");
}

/// The logins the pi that wrote `pid-<n>` was started with, once it has.
async fn told(dir: &TestDir, n: u32) -> Option<Vec<String>> {
    let pid = std::fs::read_to_string(dir.path().join(format!("log/pid-{n}"))).ok()?;
    let environ = std::fs::read(format!("/proc/{}/environ", pid.trim())).ok()?;
    let environ = String::from_utf8_lossy(&environ).into_owned();
    let logins = |v: &&str| v.starts_with("MW_MILLWRIGHT_LOGIN=") || v.starts_with("MW_FACTORY_");
    let mut found: Vec<String> = environ.split('\0').filter(logins).map(Into::into).collect();
    found.sort();
    (found.len() == 2).then_some(found)
}

/// The App's login read after pi started: the idle pi hands over at the next
/// tick, before its first pass, and the next one is started with the login
/// (tehas-app/tehas-industry#3114).
#[tokio::test(flavor = "multi_thread")]
async fn a_pi_started_before_the_login_was_read_hands_over_to_one_that_is_told_it() {
    let d = dir();
    let login = AppLogin::default();
    let logins = [login.clone(), login.clone()];
    let (session, _heard) = start_told(&d, Arc::new(Kept::default()), fake_pi(), logins);
    let wait = async |n: u32| {
        for _ in 0..1200 {
            if let Some(found) = told(&d, n).await {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("pi {n} did not start");
    };
    assert_eq!(
        wait(1).await,
        ["MW_FACTORY_LOGIN=", "MW_MILLWRIGHT_LOGIN="],
        "the login is not read yet"
    );
    login.learn("acme-industry[bot]");
    session.input(Input::Tick(1_000_000));
    assert_eq!(
        wait(2).await,
        [
            "MW_FACTORY_LOGIN=acme-industry[bot]",
            "MW_MILLWRIGHT_LOGIN=acme-industry[bot]"
        ]
    );
    let first = std::fs::read_to_string(d.path().join("log/records-1")).unwrap();
    assert!(!first.contains("Run one millwright pass."), "{first}");
}

/// The App's login read while pi is busy: the tick that finds it does not
/// cut the run short, the shift ends at the turn's settle with no tick after
/// it, before the session's own ticker first comes, and the next pi is
/// started with the login (tehas-app/tehas-industry#3114).
#[tokio::test(flavor = "multi_thread")]
async fn a_busy_pi_started_before_the_login_was_read_hands_over_once_it_settles() {
    let d = dir();
    let login = AppLogin::default();
    let logins = [login.clone(), login.clone()];
    // The session's ticker first sends the clock 30 s (its `TICK`) after the
    // session starts, so after this: what is seen before then did not wait
    // for that tick.
    let started = std::time::Instant::now();
    let first_tick = Duration::from_secs(30);
    let (session, _heard) = start_told(&d, Arc::new(Kept::default()), fake_pi(), logins);
    let log = |name: &str| std::fs::read_to_string(d.path().join("log").join(name));
    let records = async |done: &dyn Fn(&str) -> bool| {
        for _ in 0..1200 {
            let text = log("records-1").unwrap_or_default();
            if done(&text) {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out on records-1: {:?}", log("records-1"));
    };
    // The fake holds this run open until the next steer reaches it.
    session.input(Input::Admin("strand".into()));
    records(&|t| t.contains("strand")).await;
    login.learn("acme-industry[bot]");
    // The clock's own time, as the session's ticker sends it: a shift
    // started at it is not due for its hours when that ticker comes.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    session.input(Input::Tick(i64::try_from(now).unwrap()));
    // Taken after the tick, as a steer while the run goes: it reaches the
    // fake after anything the tick sent, and the run settles on it.
    session.input(Input::Admin("then this".into()));
    let prompt = serde_json::to_string(long_shift().handover_prompt).unwrap();
    let handover = prompt.trim_matches('"');
    let first = records(&|t| t.contains(handover)).await;
    let at = |what: &dyn Fn(&str) -> bool| first.lines().position(what);
    let steer = at(&|l| l.contains("then this") && l.contains("\"steer\""));
    let handed = at(&|l| l.contains(handover) && l.contains("\"prompt\""));
    // A handover read before the steer was sent while the run went.
    assert!(
        steer.is_some_and(|s| handed.is_some_and(|h| s < h)),
        "handed over while the run went: {first}"
    );
    assert_eq!(first.matches(handover).count(), 1, "{first}");
    // No second tick: the settle alone ends the shift, for the login, and
    // pi 2 is up before the ticker's first tick could have ended it. The
    // time is taken after pi 2 is seen, so a pi started by that tick is
    // never counted as before it.
    let mut second = None;
    while second.is_none() && started.elapsed() < first_tick {
        second = told(&d, 2).await;
        if second.is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let seen = started.elapsed();
    assert!(
        second.is_some() && seen < first_tick,
        "pi 2 was not up before the session's first tick: {seen:?} after the start, seen: {second:?}"
    );
    assert_eq!(
        second.unwrap(),
        [
            "MW_FACTORY_LOGIN=acme-industry[bot]",
            "MW_MILLWRIGHT_LOGIN=acme-industry[bot]"
        ]
    );
    let shifts = d.path().join(format!("state/shifts/{FACTORY}.jsonl"));
    let shifts = std::fs::read_to_string(shifts).unwrap();
    let whys: Vec<serde_json::Value> = shifts
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["why"].clone())
        .collect();
    assert_eq!(whys, ["login"], "{shifts}");
    assert_eq!(log("starts").unwrap().trim(), "2");
}

fn sender(text: &str) -> Line {
    Line {
        from: Some("ci".to_string()),
        ..line(Kind::Sender, text)
    }
}

#[test]
fn resume_lines_stay_within_the_total() {
    let lines: Vec<Line> = (0..30)
        .map(|n| {
            line(
                Kind::Millwright,
                &format!("report {n} {}", "x".repeat(RESUME_LINE_MAX)),
            )
        })
        .collect();
    let s = resume(&lines, &[]).unwrap();
    assert!(
        s.chars().count() < RESUME_MAX + 400,
        "{}",
        s.chars().count()
    );
    assert!(s.contains("report 29 "), "the newest is kept");
    assert!(!s.contains("report 0 "), "the oldest goes");
    assert!(s.contains("are left out for length"), "{s}");
    // Kept lines keep their order.
    let at = |n: u32| s.find(&format!("report {n} ")).unwrap();
    assert!(at(27) < at(28) && at(28) < at(29));
}

#[test]
fn a_long_resume_line_is_cut_with_a_marker() {
    let long = format!("{}{}", "a".repeat(RESUME_LINE_MAX), "TAIL");
    let s = resume(
        &[line(Kind::Millwright, &long), line(Kind::Admin, "short")],
        &[],
    )
    .unwrap();
    assert!(
        s.contains(&format!(
            "\nYou: {} {RESUME_CUT}",
            "a".repeat(RESUME_LINE_MAX)
        )),
        "{s}"
    );
    assert!(!s.contains("TAIL"), "{s}");
    assert!(s.contains("\nAdministrator: short"), "{s}");
    assert_eq!(s.matches(RESUME_CUT).count(), 1, "a short line is not cut");
    assert!(!s.contains("left out for length"), "{s}");
}

#[test]
fn a_cut_senders_line_stays_quoted_and_the_marker_is_not_theirs() {
    let long = format!("{}{}", "b".repeat(RESUME_LINE_MAX), "TAIL");
    let s = resume(&[sender(&long)], &[]).unwrap();
    assert!(
        s.contains(&format!(
            "\nSender ci, a program and not the administrator, wrote:\n> {}\n{RESUME_CUT}",
            "b".repeat(RESUME_LINE_MAX)
        )),
        "{s}"
    );
    assert!(!s.contains("TAIL"), "{s}");
}

#[test]
fn an_administrators_line_is_kept_over_newer_pass_reports() {
    let mut lines = vec![
        line(Kind::Admin, "please look at the red build"),
        sender("the nightly run failed"),
    ];
    lines
        .extend((0..20).map(|n| line(Kind::Millwright, &format!("pass {n} {}", "p".repeat(2000)))));
    let s = resume(&lines, &[]).unwrap();
    assert!(
        s.contains("\nAdministrator: please look at the red build"),
        "{s}"
    );
    assert!(s.contains("> the nightly run failed"), "{s}");
    assert!(s.contains("pass 19 "), "the newest report is kept");
    assert!(!s.contains("pass 0 "), "older reports go first");
    // Still oldest first: the administrator's line before the reports.
    assert!(s.find("Administrator:").unwrap() < s.find("pass 19 ").unwrap());
    assert!(
        s.chars().count() < RESUME_MAX + 400,
        "{}",
        s.chars().count()
    );
}

#[test]
fn resume_lines_of_only_reading_give_nothing() {
    assert_eq!(resume(&[line(Kind::Working, "reading")], &[]), None);
}

/// The in-memory keeper keeps by the store's rules
/// (`testing::keeps_as_the_store_does`), which the workshop's store is held to as well.
#[test]
fn kept_keeps_as_the_store_does() {
    testing::keeps_as_the_store_does(&Kept::default(), super::support::some_waits());
}

/// The end of what a new pi is told of a message a restart left.
const LEFT: &str = "Do not take it up again unasked.]";

fn unix_now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap().as_secs()).unwrap()
}

/// A sender's message posted `days` days and `seconds` seconds ago.
fn sent_ago(text: &str, days: i64, seconds: i64) -> Line {
    Line {
        at: unix_now() - days * 24 * 3600 - seconds,
        ..sender(text)
    }
}

fn notes(kept: &Kept) -> Vec<String> {
    let lines = kept.since(FACTORY, 0, 1000).unwrap();
    lines
        .into_iter()
        .filter(|(_, l)| l.kind == Kind::Note)
        .map(|(_, l)| l.text)
        .collect()
}

/// A message told of as left without an answer says so under its quote, in
/// industry's words, and no other line does.
#[test]
fn a_message_left_without_an_answer_says_so_where_a_new_pi_reads_it() {
    let (left, done) = (sender("fix #1"), sender("fix #2"));
    let lines = [left.clone(), done, line(Kind::Admin, "hello")];
    let s = resume(&lines, &[left]).unwrap();
    assert!(s.contains("\n> fix #1\n[The workshop started again"), "{s}");
    assert_eq!(s.matches(LEFT).count(), 1, "{s}");
}

/// The chat's note names the newest five messages of the last 7 days, and
/// counts the others of them. An older one is marked without a word.
#[tokio::test(flavor = "multi_thread")]
async fn the_note_at_a_start_tells_of_the_messages_of_seven_days() {
    let kept = Arc::new(Kept::default());
    let mut ids = Vec::new();
    for (text, days, seconds) in [("last year", 365, 0), ("just over", 7, 60)] {
        kept.append(FACTORY, &sent_ago(text, days, seconds))
            .unwrap();
    }
    for n in 0..6 {
        let l = sent_ago(&format!("new {n}"), 6, 0);
        ids.push(kept.append(FACTORY, &l).unwrap());
    }
    let d = dir();
    drop(start_on(&d, kept.clone()));
    let named: Vec<String> = ids[1..]
        .iter()
        .rev()
        .map(|i| format!("{i} from ci"))
        .collect();
    let note = format!(
        "The workshop started again before these messages were answered: {} and 1 older. \
         Millwright does not take them up again by itself.",
        named.join(", ")
    );
    assert_eq!(notes(&kept), [note]);
    assert_eq!(kept.unanswered(FACTORY, 100).unwrap().len(), 8);
    // The next start has nothing new to tell.
    drop(start_on(&d, kept.clone()));
    assert_eq!(notes(&kept).len(), 1);
    // One alone is told of as one.
    let id = kept.append(FACTORY, &sent_ago("alone", 0, 0)).unwrap();
    drop(start_on(&d, kept.clone()));
    let note = format!(
        "The workshop started again before this message was answered: {id} from ci. \
         Millwright does not take it up again by itself."
    );
    assert_eq!(notes(&kept)[1], note);
}

#[tokio::test(flavor = "multi_thread")]
async fn old_messages_alone_are_marked_without_a_word() {
    let kept = Arc::new(Kept::default());
    kept.append(FACTORY, &sent_ago("last year", 365, 0))
        .unwrap();
    let d = dir();
    let (session, _r) = start_on(&d, kept.clone());
    assert!(notes(&kept).is_empty());
    assert_eq!(kept.unanswered(FACTORY, 100).unwrap().len(), 1);
    // Nor is the session told, though it reads the line.
    session.input(Input::Admin("hello".into()));
    let told = prompted(&d, 1).await;
    assert!(told.contains("last year"), "{told}");
    assert!(!told.contains("started again before"), "{told}");
}

/// What the fake's start `n` read, once it read a prompt.
async fn prompted(d: &TestDir, n: usize) -> String {
    for _ in 0..1200 {
        let read = std::fs::read_to_string(d.path().join(format!("log/records-{n}")));
        if let Ok(text) = read
            && text.contains("\"type\":\"prompt\"")
            && text.ends_with('\n')
        {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("start {n} of the fake read no prompt");
}

/// pi's own restart is none of the workshop's: the message goes to the next
/// pi, which answers it, and no mark is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_a_new_pi_takes_over_is_not_marked() {
    let kept = Arc::new(Kept::default());
    let d = dir();
    std::fs::write(d.path().join("log/die-reading"), "1\n").unwrap();
    let (session, _r) = start_on(&d, kept.clone());
    let l = sent_ago("fix #1", 0, 0);
    let id = kept.append(FACTORY, &l).unwrap();
    session.input(Input::Sender {
        id,
        name: "ci".into(),
        text: l.text,
    });
    for _ in 0..1200 {
        if kept.answer(FACTORY, id).unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(kept.answer(FACTORY, id).unwrap().as_deref(), Some(REPLY));
    let told = prompted(&d, 2).await;
    assert!(told.contains("fix #1"), "{told}");
    assert!(!told.contains(LEFT), "{told}");
    assert!(kept.unanswered(FACTORY, 100).unwrap().is_empty());
}

/// A store that cannot mark them stops no session.
#[tokio::test(flavor = "multi_thread")]
async fn a_mark_that_is_not_kept_stops_no_session() {
    let kept = Arc::new(Kept::new(Mode::Refuses));
    let d = dir();
    let (session, _r) = start_on(&d, kept.clone());
    assert!(kept.refused().contains(&"leave_unanswered".to_owned()));
    session.input(Input::Admin("hello".into()));
    prompted(&d, 1).await;
}
