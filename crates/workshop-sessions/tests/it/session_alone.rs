//! A session with no store behind it: what it keeps goes through [`Keep`]
//! alone, here an in-memory one, and the parts of a session that need no
//! keeper at all (pi's environment, the lines a new pi is told).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use testing::TestDir;
use tokio::sync::broadcast;
use workshop_sessions::line::{Kind, Line};
use workshop_sessions::pacer::{Input, Schedule};
use workshop_sessions::scrub::Scrub;
use workshop_sessions::session::{
    Keep, RESUME_CUT, RESUME_LINE_MAX, RESUME_MAX, Reach, Session, Spec, pi_args, pi_env, resume,
};
use workshop_sessions::shift::{self, Shift};

const FACTORY: &str = "acme-web";
const REPLY: &str = "It printed `hello-from-shell`.";

fn dir() -> TestDir {
    let d = TestDir::new("chat-session");
    std::fs::create_dir_all(d.join("log")).unwrap();
    std::fs::create_dir_all(d.join("state")).unwrap();
    d
}

fn fake_pi() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi")
}

/// A shift that never falls due in a test.
fn long_shift() -> Shift {
    shift::millwright(8, 56000)
}

fn line(kind: Kind, text: &str) -> Line {
    Line {
        kind,
        text: text.to_string(),
        links: Vec::new(),
        at: 1,
        from: None,
    }
}

/// How the in-memory [`Keep`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// As a store does.
    Keeps,
    /// Every call fails, as a store whose disk is gone would.
    Refuses,
    /// It keeps, but `recent` gives nothing back, as a store emptied
    /// between a write and a read would.
    Forgets,
}

/// A [`Keep`] in memory: what a session keeps, with no store behind it.
/// `refused` holds each call it refused, with the line's text for an
/// append, so a test sees what the session asked of it.
struct Kept {
    mode: std::sync::Mutex<Mode>,
    lines: std::sync::Mutex<Vec<(String, Line)>>,
    shifts: std::sync::Mutex<Vec<(String, Option<String>)>>,
    refused: std::sync::Mutex<Vec<String>>,
}

impl Kept {
    fn new(mode: Mode) -> Kept {
        Kept {
            mode: std::sync::Mutex::new(mode),
            lines: std::sync::Mutex::default(),
            shifts: std::sync::Mutex::default(),
            refused: std::sync::Mutex::default(),
        }
    }

    fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    /// Err when refusing, and the call is noted.
    fn check(&self, call: &str) -> Result<(), String> {
        if *self.mode.lock().unwrap() == Mode::Refuses {
            self.refused.lock().unwrap().push(call.to_owned());
            return Err(format!("store: {call} refused"));
        }
        Ok(())
    }

    fn refused(&self) -> Vec<String> {
        self.refused.lock().unwrap().clone()
    }
}

impl Default for Kept {
    fn default() -> Kept {
        Kept::new(Mode::Keeps)
    }
}

impl Keep for Kept {
    fn open_shift(
        &self,
        factory: &str,
        _started: i64,
        skills: Option<&str>,
        _repos: &std::collections::BTreeMap<String, String>,
    ) -> Result<i64, String> {
        self.check("open_shift")?;
        let mut shifts = self.shifts.lock().unwrap();
        shifts.push((factory.to_owned(), skills.map(str::to_owned)));
        Ok(shifts.len() as i64)
    }

    fn close_shift(&self, _id: i64, _end: &shift::ShiftEnd, _ended: i64) -> Result<(), String> {
        self.check("close_shift")
    }

    fn add_skill_read(&self, _shift: i64, _path: &str) -> Result<(), String> {
        self.check("add_skill_read")
    }

    fn add_guard_hold(&self, _factory: &str, _day: &str) -> Result<(), String> {
        self.check("add_guard_hold")
    }

    fn guard_holds(&self, _factory: &str, _day: &str) -> Result<u32, String> {
        self.check("guard_holds")?;
        Ok(0)
    }

    fn append(&self, factory: &str, line: &Line) -> Result<i64, String> {
        self.check(&format!("append {}", line.text))?;
        let mut lines = self.lines.lock().unwrap();
        lines.push((factory.to_owned(), line.clone()));
        Ok(lines.len() as i64)
    }

    fn set_answer(&self, _factory: &str, _id: i64, _answer: &str) -> Result<(), String> {
        self.check("set_answer")
    }

    fn recent(&self, factory: &str, limit: u32) -> Result<Vec<Line>, String> {
        self.check("recent")?;
        if *self.mode.lock().unwrap() == Mode::Forgets {
            return Ok(Vec::new());
        }
        let lines = self.lines.lock().unwrap();
        let mine: Vec<Line> = lines
            .iter()
            .filter(|(f, _)| f == factory)
            .map(|(_, l)| l.clone())
            .collect();
        let skip = mine.len().saturating_sub(limit as usize);
        Ok(mine.into_iter().skip(skip).collect())
    }

    fn waits(&self, _factory: &str) -> Result<workshop_sessions::ask::Waits, String> {
        self.check("waits")?;
        Ok(workshop_sessions::ask::Waits::default())
    }

    fn set_waits(&self, _factory: &str, _w: &workshop_sessions::ask::Waits) -> Result<(), String> {
        self.check("set_waits")
    }
}

/// A session on `kept` with the fake pi.
fn start_on(dir: &TestDir, kept: Arc<Kept>) -> (Session, broadcast::Receiver<(String, i64)>) {
    let state = dir.path().join("state");
    let spec = Spec {
        factory: FACTORY.to_string(),
        program: fake_pi(),
        instance_env: None,
        args: pi_args(&state, "example-model"),
        env: vec![(
            "FAKE_PI_LOG".to_string(),
            dir.path().join("log").display().to_string(),
        )],
        state,
        skills: dir.path().join("skills"),
        scrub: Scrub::default(),
        passed: None,
        shell: None,
        pass_max_age: None,
    };
    let (notify, heard) = broadcast::channel(64);
    let session = Session::start(spec, kept, Schedule::default(), long_shift(), notify);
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

#[test]
fn pi_env_names_the_patrols_gh_only_when_there_is_a_patrol() {
    let d = dir();
    let mut reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        instance_env: d.path().join("instance.env"),
        gh_config_dir: d.path().join("gh"),
        patrol_gh: None,
    };
    let named = |reach: &Reach| {
        pi_env(FACTORY, reach)
            .into_iter()
            .find(|(n, _)| n == "MW_PATROL_GH")
            .map(|(_, v)| v)
    };
    assert_eq!(named(&reach), None);
    reach.patrol_gh = Some(d.path().join("patrol-gh"));
    assert_eq!(
        named(&reach),
        Some(d.path().join("patrol-gh").display().to_string())
    );
}

#[test]
fn pi_env_has_the_reach_and_no_secret() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        instance_env: d.path().join("instance.env"),
        gh_config_dir: d.path().join("gh"),
        patrol_gh: None,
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
    assert_eq!(get("MW_GRANT"), "millwright");
    assert_eq!(get("MW_WATCHED"), "1");
    assert_eq!(get("MW_MCP_URL"), "https://acme-web.example.com/mcp");
    assert_eq!(
        get("MW_MCP_KEY_FILE"),
        d.path().join("acme-web.mcp-key").display().to_string()
    );
    assert_eq!(
        get("GH_CONFIG_DIR"),
        d.path().join("gh").display().to_string()
    );
    // pi's bash tool and its read tool see all of this, and /proc/<pid>/environ
    // keeps it for pi's whole life: the keys are not here, only where they are.
    for (name, _) in &env {
        assert!(!name.contains("KEY") || name == "MW_MCP_KEY_FILE", "{name}");
    }
}

#[test]
fn the_factorys_login_is_the_apps_never_what_instance_env_names() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        instance_env: d.path().join("instance.env"),
        gh_config_dir: d.path().join("gh"),
        patrol_gh: None,
    };
    let login = |env: Vec<(String, String)>| {
        env.into_iter()
            .find(|(k, _)| k == "MW_FACTORY_LOGIN")
            .map(|(_, v)| v)
    };
    // An old instance.env still names a bot of its own: it is not read.
    std::fs::write(&reach.instance_env, "TEHAS_BOT_LOGIN=acme-bot[bot]\n").unwrap();
    assert_eq!(login(pi_env(FACTORY, &reach)), None);
    // Serve adds the app's login for both, once GitHub has said it.
    let mut env = pi_env(FACTORY, &reach);
    env.extend(workshop_sessions::session::app_logins(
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
    env.extend(workshop_sessions::session::app_logins(
        "acme-industry[bot]",
        "acme-web-app[bot]",
    ));
    assert_eq!(login(env.clone()).as_deref(), Some("acme-web-app[bot]"));
    assert!(env.contains(&(
        "MW_MILLWRIGHT_LOGIN".to_owned(),
        "acme-industry[bot]".to_owned()
    )));
}

#[test]
fn pi_env_does_not_name_the_millwrights_login_from_instance_env() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        instance_env: d.path().join("instance.env"),
        gh_config_dir: d.path().join("gh"),
        patrol_gh: None,
    };
    let own = |env: Vec<(String, String)>| {
        env.into_iter()
            .find(|(k, _)| k == "MW_MILLWRIGHT_LOGIN")
            .map(|(_, v)| v)
    };
    assert_eq!(own(pi_env(FACTORY, &reach)), None);
    std::fs::write(
        &reach.instance_env,
        "TEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n",
    )
    .unwrap();
    // The login is the app's, which serve gets from GitHub and adds.
    assert_eq!(own(pi_env(FACTORY, &reach)), None);
}

#[test]
fn pi_env_has_the_feed_from_instance_env() {
    let d = dir();
    let instance_env = d.path().join("instance.env");
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.path().join("acme-web.mcp-key"),
        instance_env: instance_env.clone(),
        gh_config_dir: d.path().join("gh"),
        patrol_gh: None,
    };
    let feed = || {
        let env = pi_env(FACTORY, &reach);
        env.into_iter()
            .find(|(n, _)| n == "MW_FEED")
            .map(|(_, v)| v)
            .expect("no MW_FEED")
    };

    // Unreadable: no file, then a directory where the file should be.
    assert_eq!(feed(), "0");
    std::fs::create_dir(&instance_env).unwrap();
    assert_eq!(feed(), "0");
    std::fs::remove_dir(&instance_env).unwrap();

    for (text, want) in [
        ("TEHAS_REPO=acme/acme-web\nTEHAS_MILLWRIGHT_FEED=1\n", "1"),
        ("TEHAS_MILLWRIGHT_FEED=\"1\"\n", "1"),
        ("TEHAS_MILLWRIGHT_FEED=0\n", "0"),
        ("TEHAS_MILLWRIGHT_FEED=\n", "0"),
        ("TEHAS_MILLWRIGHT_FEED=yes\n", "0"),
        ("# TEHAS_MILLWRIGHT_FEED=1\n", "0"),
        ("TEHAS_REPO=acme/acme-web\n", "0"),
    ] {
        std::fs::write(&instance_env, text).unwrap();
        assert_eq!(feed(), want, "{text}");
    }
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
    let s = resume(&lines).unwrap();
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
    let s = resume(&[line(Kind::Millwright, &long), line(Kind::Admin, "short")]).unwrap();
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
    let s = resume(&[sender(&long)]).unwrap();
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
    let s = resume(&lines).unwrap();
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
    assert_eq!(resume(&[line(Kind::Working, "reading")]), None);
}
