use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use chat::line::{Kind, Line};
use chat::pacer::{Input, Schedule};
use chat::scrub::{REMOVED, Scrub};
use chat::session::{Reach, Session, Spec, pi_args, pi_env};
use chat::store::Store;
use tokio::sync::broadcast;

const FACTORY: &str = "acme-web";
const REPLY: &str = "It printed `hello-from-shell`.";
/// Stands in for a secret: long enough to be a key.
const KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "chat-session-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("log")).unwrap();
    std::fs::create_dir_all(d.join("state")).unwrap();
    Dir(d)
}

fn fake_pi() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi")
}

struct Running {
    dir: Dir,
    store: Arc<Store>,
    session: Session,
}

impl Running {
    fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.0.join("log").join(name)).unwrap_or_default()
    }

    fn state(&self) -> PathBuf {
        self.dir.0.join("state")
    }

    fn lines(&self) -> Vec<Line> {
        self.store
            .since(FACTORY, 0, 1000)
            .unwrap()
            .into_iter()
            .map(|(_, l)| l)
            .collect()
    }

    /// Waits up to ten seconds for the stored lines to satisfy `done`.
    async fn until(&self, what: &str, done: impl Fn(&[Line]) -> bool) -> Vec<Line> {
        for _ in 0..200 {
            let lines = self.lines();
            if done(&lines) {
                return lines;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for {what}: {:?}", self.lines());
    }

    /// Waits up to ten seconds for the fake's file `name` to satisfy `done`.
    async fn log_until(&self, name: &str, done: impl Fn(&str) -> bool) -> String {
        for _ in 0..200 {
            let text = self.log(name);
            if done(&text) {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!(
            "timed out waiting on the fake's {name}: {:?}",
            self.log(name)
        );
    }

    /// Waits up to ten seconds for the fake's file `name` to exist.
    async fn file(&self, name: &str) -> String {
        for _ in 0..200 {
            let text = self.log(name);
            if !text.is_empty() {
                return text;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for the fake's {name}");
    }
}

fn start_with(program: PathBuf, seed: &[Line]) -> Running {
    start_keeping(program, seed, Scrub::default())
}

/// A session that knows `secret`.
fn start_scrubbed(program: PathBuf, secret: &str) -> Running {
    let scrub = Scrub::default();
    scrub.add(secret);
    start_keeping(program, &[], scrub)
}

fn start_keeping(program: PathBuf, seed: &[Line], scrub: Scrub) -> Running {
    let dir = dir();
    let store = Arc::new(Store::open(&dir.0.join("chat.db")).unwrap());
    for l in seed {
        store.append(FACTORY, l).unwrap();
    }
    let state = dir.0.join("state");
    let spec = Spec {
        factory: FACTORY.to_string(),
        program,
        args: pi_args(&state, "example-model"),
        env: vec![
            (
                "FAKE_PI_LOG".to_string(),
                dir.0.join("log").display().to_string(),
            ),
            ("FAKE_SECRET".to_string(), KEY.to_string()),
        ],
        state,
        scrub,
    };
    let (notify, _) = broadcast::channel(64);
    let session = Session::start(spec, store.clone(), Schedule::default(), notify);
    Running {
        dir,
        store,
        session,
    }
}

fn start() -> Running {
    start_with(fake_pi(), &[])
}

fn said(lines: &[Line]) -> usize {
    lines.iter().filter(|l| l.kind == Kind::Millwright).count()
}

fn notes(lines: &[Line]) -> Vec<&Line> {
    lines.iter().filter(|l| l.kind == Kind::Note).collect()
}

fn line(kind: Kind, text: &str) -> Line {
    Line {
        kind,
        text: text.to_string(),
        links: Vec::new(),
        at: 1,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn prompt_gives_a_millwright_line() {
    let r = start();
    r.session
        .input(Input::Admin("what does the shell say".into()));
    let lines = r.until("a reply", |l| said(l) == 1).await;
    let reply: Vec<&Line> = lines
        .iter()
        .filter(|l| l.kind == Kind::Millwright)
        .collect();
    assert_eq!(reply[0].text, REPLY);
    assert!(
        r.log("records-1").contains("what does the shell say"),
        "{}",
        r.log("records-1")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn new_lines_are_announced() {
    let dir = dir();
    let store = Arc::new(Store::open(&dir.0.join("chat.db")).unwrap());
    let state = dir.0.join("state");
    let spec = Spec {
        factory: FACTORY.to_string(),
        program: fake_pi(),
        args: pi_args(&state, "example-model"),
        env: vec![(
            "FAKE_PI_LOG".to_string(),
            dir.0.join("log").display().to_string(),
        )],
        state,
        scrub: Scrub::default(),
    };
    let (notify, mut heard) = broadcast::channel(64);
    let session = Session::start(spec, store.clone(), Schedule::default(), notify);
    session.input(Input::Admin("hello".into()));
    let (factory, seq) = tokio::time::timeout(Duration::from_secs(10), heard.recv())
        .await
        .expect("no announcement")
        .unwrap();
    assert_eq!(factory, FACTORY);
    let stored = store.since(FACTORY, seq - 1, 1).unwrap();
    assert_eq!(stored[0].0, seq);
}

#[tokio::test(flavor = "multi_thread")]
async fn raw_output_goes_to_transcript_not_store() {
    let r = start();
    r.session.input(Input::Admin("run it".into()));
    let lines = r.until("a reply", |l| said(l) == 1).await;
    let transcript = std::fs::read_to_string(
        r.state()
            .join("transcripts")
            .join(format!("{FACTORY}.jsonl")),
    )
    .unwrap();
    assert!(
        transcript.contains("echo hello-from-shell"),
        "the transcript lacks the command"
    );
    assert!(transcript.contains("agent_settled"));
    for l in &lines {
        assert!(!l.text.contains("echo hello-from-shell"), "{l:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn transcript_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let r = start();
    r.session.input(Input::Admin("run it".into()));
    r.until("a reply", |l| said(l) == 1).await;
    let path = r
        .state()
        .join("transcripts")
        .join(format!("{FACTORY}.jsonl"));
    let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "{mode:o}");
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_exit_restarts_and_notes_it() {
    let r = start();
    r.session.input(Input::Admin("die".into()));
    // The message pi stopped on goes to the next pi once, which stops on it
    // too; it is not sent a third time.
    let lines = r
        .until("the note on the message", |l| {
            notes(l).iter().any(|n| n.text.contains("not sent again"))
        })
        .await;
    r.until("two restart notes", |l| {
        notes(l)
            .iter()
            .filter(|n| n.text.contains("restarted"))
            .count()
            == 2
    })
    .await;
    let dropped: Vec<&Line> = notes(&lines)
        .into_iter()
        .filter(|n| n.text.contains("not sent again"))
        .collect();
    assert_eq!(dropped.len(), 1, "{lines:?}");
    assert!(dropped[0].text.contains("\"die\""), "{dropped:?}");
    r.log_until("starts", |t| t.trim() == "3").await;
    r.session.input(Input::Admin("are you back".into()));
    r.until("a reply after the restart", |l| said(l) >= 1).await;
    let third = r
        .log_until("records-3", |t| t.contains("are you back"))
        .await;
    assert!(!third.contains("\"die\""), "{third}");
    assert_eq!(r.log("starts").trim(), "3");
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_prompt_carries_recent_lines() {
    let r = start();
    r.session.input(Input::Admin("first".into()));
    r.until("a reply", |l| said(l) == 1).await;
    r.session.input(Input::Admin("die".into()));
    let first = r.file("records-2").await;
    let first = first.lines().next().unwrap();
    assert!(first.contains("Where you left off"), "{first}");
    // The reply as JSON escapes it in the record.
    assert!(first.contains("It printed `hello-from-shell`."), "{first}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_service_resumes_from_the_store() {
    let r = start_with(
        fake_pi(),
        &[line(Kind::Millwright, "#7 is waiting for your approval.")],
    );
    let first = r.file("records-1").await;
    let first = first.lines().next().unwrap();
    assert!(first.contains("Where you left off"), "{first}");
    assert!(
        first.contains("#7 is waiting for your approval."),
        "{first}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_waiting_after_restart_follows_the_summary() {
    let r = start();
    r.session.input(Input::Admin("first".into()));
    r.until("a reply", |l| said(l) == 1).await;
    r.session.input(Input::Admin("die".into()));
    r.session.input(Input::Admin("then this".into()));
    // "then this" reaches the dying pi as a steer, waits while it is down,
    // or steers the next pi's first turn; it is never lost, and the next
    // pi hears where it left off first. The keeper can see pi 1 exit before
    // it reads "then this"; then "die" alone is resent, pi 2 dies on it too,
    // and "then this" goes on to pi 3. Either way is right.
    let mut records = String::new();
    for _ in 0..200 {
        if let Some(t) = ["records-2", "records-3"]
            .map(|n| r.log(n))
            .into_iter()
            .find(|t| t.contains("then this"))
        {
            records = t;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        records.contains("then this"),
        "timed out: {:?} {:?}",
        r.log("records-2"),
        r.log("records-3")
    );
    let first = records.lines().next().unwrap();
    assert!(first.contains("Where you left off"), "{first}");
    let summary_at = records.find("Where you left off").unwrap();
    let message_at = records.find("then this").unwrap();
    assert!(summary_at < message_at, "{records}");
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_not_in_argv() {
    let r = start();
    let pid = r.file("pid-1").await;
    let cmdline = std::fs::read(format!("/proc/{}/cmdline", pid.trim())).unwrap();
    let cmdline = String::from_utf8_lossy(&cmdline);
    assert!(cmdline.contains("--mode"), "{cmdline}");
    assert!(!cmdline.contains(KEY), "{cmdline}");
    assert!(!cmdline.contains("FAKE_PI_LOG"), "{cmdline}");
    // What the spec gives does reach the child, in its environment.
    let environ = std::fs::read(format!("/proc/{}/environ", pid.trim())).unwrap();
    assert!(String::from_utf8_lossy(&environ).contains(KEY));
}

/// A pi that reads one prompt and prints `records`, which name the key $KEY.
fn pi_printing(d: &Dir, records: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = d.0.join("printing-pi");
    let text = format!(
        "#!/usr/bin/env bash\nread -r _\ncat <<'RECORDS'\n{}\nRECORDS\nsleep 30\n",
        records.replace("$KEY", KEY)
    );
    std::fs::write(&program, text).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[tokio::test(flavor = "multi_thread")]
async fn a_known_secret_is_kept_out_of_the_transcript_and_the_lines() {
    let d = dir();
    let half = &KEY[..KEY.len() / 2];
    // Printed with pi's shapes: while it streams each record holds the text
    // so far, so a key can stand in one cut short, which no match can find.
    let records = [
        r#"{"type":"response","command":"prompt","success":true,"data":{"disposition":"started"}}"#
            .to_owned(),
        r#"{"type":"tool_execution_start","toolName":"bash","args":{"command":"env"}}"#.to_owned(),
        format!(
            r#"{{"type":"tool_execution_update","toolName":"bash","partialResult":{{"content":[{{"type":"text","text":"T={half}"}}]}}}}"#
        ),
        r#"{"type":"tool_execution_end","toolName":"bash","result":{"content":[{"type":"text","text":"T=$KEY"}]}}"#
            .to_owned(),
        format!(
            r#"{{"type":"message_update","assistantMessageEvent":{{"type":"text_delta","delta":"{half}"}},"message":{{"role":"assistant","content":[{{"type":"text","text":"{half}"}}]}}}}"#
        ),
        format!(
            r#"{{"type":"message_update","assistantMessageEvent":{{"type":"text_delta","delta":"{}"}}}}"#,
            &KEY[KEY.len() / 2..]
        ),
        r#"{"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"It is $KEY."}]}}"#
            .to_owned(),
        r#"{"type":"agent_settled"}"#.to_owned(),
    ]
    .join("\n");
    let program = pi_printing(&d, &records);
    let r = start_scrubbed(program, KEY);
    r.session.input(Input::Admin("run it".into()));
    let lines = r.until("a reply", |l| said(l) == 1).await;
    let transcript = std::fs::read_to_string(
        r.state()
            .join("transcripts")
            .join(format!("{FACTORY}.jsonl")),
    )
    .unwrap();
    assert!(!transcript.contains(KEY), "{transcript}");
    assert!(!transcript.contains(half), "{transcript}");
    assert!(transcript.contains(REMOVED), "{transcript}");
    assert!(transcript.contains("agent_settled"), "{transcript}");
    assert!(!transcript.contains("_update"), "{transcript}");
    for l in &lines {
        assert!(!l.text.contains(KEY), "{l:?}");
    }
    assert!(lines.iter().any(|l| l.text.contains(REMOVED)), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn parent_environment_is_not_passed_on() {
    // cargo runs the tests with CARGO_* set; none of it is the child's.
    assert!(std::env::var("CARGO_MANIFEST_DIR").is_ok());
    let r = start();
    let pid = r.file("pid-1").await;
    let environ = std::fs::read(format!("/proc/{}/environ", pid.trim())).unwrap();
    let environ = String::from_utf8_lossy(&environ);
    assert!(!environ.contains("CARGO_"), "{environ}");
    assert!(environ.split('\0').any(|kv| kv.starts_with("PATH=")));
}

#[tokio::test(flavor = "multi_thread")]
async fn system_prompt_has_rules_and_voice() {
    let r = start();
    let args = r.file("args-1").await;
    let args: Vec<&str> = args.lines().collect();
    let at = args
        .iter()
        .position(|a| *a == "--append-system-prompt")
        .expect("no --append-system-prompt");
    let path = PathBuf::from(args[at + 1]);
    assert_eq!(path, r.state().join("system.md"));
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("\n## Rules\n"), "{text}");
    assert!(text.contains("\n## How you talk\n"), "{text}");
    assert!(text.contains("Never stop a running cycle"), "{text}");
    assert!(!text.contains('\u{2014}'), "an em dash in system.md");
    assert!(args.windows(2).any(|w| w == ["--mode", "rpc"]), "{args:?}");
    assert!(
        args.windows(2).any(|w| w == ["--model", "example-model"]),
        "{args:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_prompt_is_noted_and_frees_the_pacer() {
    let r = start();
    r.session.input(Input::Admin("refuse".into()));
    r.until("a refusal note", |l| !notes(l).is_empty()).await;
    // Were the pacer still waiting for the refused turn, this would go as a
    // steer, which the fake does not answer.
    r.session.input(Input::Admin("and now".into()));
    r.until("a reply", |l| said(l) == 1).await;
    assert!(
        r.log("records-1")
            .lines()
            .any(|l| l.contains("and now") && l.contains("\"prompt\""))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_steer_is_noted() {
    let r = start();
    r.session.input(Input::Admin("strand".into()));
    r.log_until("records-1", |t| t.contains("strand")).await;
    // The run is still going, so this goes as a steer, and pi refuses it.
    r.session.input(Input::Admin("/refuse".into()));
    let lines = r
        .until("a refusal note", |l| {
            notes(l)
                .iter()
                .any(|n| n.text.contains("could not take the last message"))
        })
        .await;
    assert_eq!(said(&lines), 1, "{lines:?}");
    // The pacer is free: this is a prompt, not a steer.
    r.session.input(Input::Admin("and now".into()));
    r.until("a reply", |l| said(l) == 2).await;
    assert!(
        r.log("records-1")
            .lines()
            .any(|l| l.contains("and now") && l.contains("\"prompt\""))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_program_gives_up_and_says_so() {
    let r = start_with(PathBuf::from("/nonexistent/pi"), &[]);
    let lines = r
        .until("a give-up note", |l| {
            notes(l).iter().any(|n| n.text.contains("stopped"))
        })
        .await;
    let last = notes(&lines).last().unwrap().text.clone();
    assert!(last.contains("5 times"), "{last}");
}

#[test]
fn pi_env_has_the_reach_and_no_secret() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.0.join("acme-web.mcp-key"),
        instance_env: d.0.join("instance.env"),
        gh_config_dir: d.0.join("gh"),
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
    assert_eq!(get("MW_MCP_URL"), "https://acme-web.example.com/mcp");
    assert_eq!(
        get("MW_MCP_KEY_FILE"),
        d.0.join("acme-web.mcp-key").display().to_string()
    );
    assert_eq!(get("GH_CONFIG_DIR"), d.0.join("gh").display().to_string());
    // pi's bash tool and its read tool see all of this, and /proc/<pid>/environ
    // keeps it for pi's whole life: the keys are not here, only where they are.
    for (name, _) in &env {
        assert!(!name.contains("KEY") || name == "MW_MCP_KEY_FILE", "{name}");
    }
}

#[test]
fn pi_env_names_the_factorys_login_when_instance_env_does() {
    let d = dir();
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.0.join("acme-web.mcp-key"),
        instance_env: d.0.join("instance.env"),
        gh_config_dir: d.0.join("gh"),
    };
    let login = |env: Vec<(String, String)>| {
        env.into_iter()
            .find(|(k, _)| k == "MW_FACTORY_LOGIN")
            .map(|(_, v)| v)
    };
    // Not set here, so the factory's millwright.env may still name it.
    assert_eq!(login(pi_env(FACTORY, &reach)), None);
    std::fs::write(&reach.instance_env, "TEHAS_BOT_LOGIN=acme-bot[bot]\n").unwrap();
    assert_eq!(
        login(pi_env(FACTORY, &reach)).as_deref(),
        Some("acme-bot[bot]")
    );
}

#[test]
fn pi_env_has_the_feed_from_instance_env() {
    let d = dir();
    let instance_env = d.0.join("instance.env");
    let reach = Reach {
        mcp_url: "https://acme-web.example.com/mcp".into(),
        mcp_key_file: d.0.join("acme-web.mcp-key"),
        instance_env: instance_env.clone(),
        gh_config_dir: d.0.join("gh"),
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

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_message_reaches_the_next_pi_once_and_never_a_third() {
    let r = start();
    // pi 1 has read the store, so "first" is not also where it left off.
    r.file("pid-1").await;
    // As the page does: the line is stored, then handed to the session.
    let say = |m: &str| {
        r.store.append(FACTORY, &line(Kind::Admin, m)).unwrap();
        r.session.input(Input::Admin(m.into()));
    };
    say("first");
    r.until("a reply", |l| said(l) == 1).await;
    say("die");
    r.until("the note on the message", |l| {
        notes(l).iter().any(|n| n.text.contains("not sent again"))
    })
    .await;
    r.log_until("starts", |t| t.trim() == "3").await;
    let second = r.log("records-2");
    assert_eq!(second.matches("die").count(), 1, "{second}");
    say("are you back");
    let third = r
        .log_until("records-3", |t| t.contains("are you back"))
        .await;
    assert!(!third.contains("die"), "{third}");
    // What was answered before the stops is still where it left off.
    assert!(third.contains("Administrator: first"), "{third}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_pi_gets_the_system_prompt_even_when_it_was_removed() {
    let r = start();
    assert_eq!(r.file("system-1").await, chat::session::SYSTEM);
    std::fs::remove_file(r.state().join("system.md")).unwrap();
    r.session.input(Input::Admin("die".into()));
    // pi takes a missing file's path as the prompt text, so a pi must never
    // start without it.
    assert_eq!(r.file("system-2").await, chat::session::SYSTEM);
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_sharing_a_state_directory_each_read_the_whole_prompt() {
    let d = dir();
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
    let state = d.0.join("state");
    let (notify, _) = broadcast::channel(64);
    let mut sessions = Vec::new();
    for i in 0..12 {
        let log = d.0.join(format!("log-{i}"));
        std::fs::create_dir_all(&log).unwrap();
        let spec = Spec {
            factory: format!("factory-{i}"),
            program: fake_pi(),
            args: pi_args(&state, "example-model"),
            env: vec![("FAKE_PI_LOG".to_string(), log.display().to_string())],
            state: state.clone(),
            scrub: Scrub::default(),
        };
        sessions.push((
            log,
            Session::start(spec, store.clone(), Schedule::default(), notify.clone()),
        ));
    }
    for (log, _) in &sessions {
        let path = log.join("system-1");
        let mut text = String::new();
        for _ in 0..200 {
            text = std::fs::read_to_string(&path).unwrap_or_default();
            if !text.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(text, chat::session::SYSTEM, "{}", path.display());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_steer_queued_as_pi_settles_is_answered() {
    let r = start();
    r.session.input(Input::Admin("strand".into()));
    r.log_until("records-1", |t| t.contains("strand")).await;
    // The pacer still counts pi as running, so this goes as a steer, and
    // the fake settles before it reads it.
    r.session.input(Input::Admin("then this".into()));
    r.until("a reply to the steer too", |l| said(l) == 2).await;
    let records = r.log("records-1");
    let steer_at = records
        .lines()
        .position(|l| l.contains("then this") && l.contains("\"steer\""))
        .unwrap_or_else(|| panic!("no steer: {records}"));
    assert!(
        records
            .lines()
            .skip(steer_at + 1)
            .any(|l| l.contains("\"prompt\"")),
        "no turn started for the steer: {records}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_steer_queued_as_pi_settles_reaches_the_next_pi_when_pi_stops() {
    let r = start();
    r.session.input(Input::Admin("strand".into()));
    r.log_until("records-1", |t| t.contains("strand")).await;
    // The fake stops on the turn that reads it.
    r.session.input(Input::Admin("die".into()));
    let second = r.log_until("records-2", |t| t.contains("die\"")).await;
    assert!(second.contains("Where you left off"), "{second}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_answered_before_a_queued_steer_is_not_sent_again() {
    let r = start();
    r.session.input(Input::Admin("strand".into()));
    r.log_until("records-1", |t| t.contains("strand")).await;
    r.session.input(Input::Admin("die".into()));
    let second = r.log_until("records-2", |t| t.contains("die\"")).await;
    // "strand" was answered before pi stopped; it is in the summary only.
    let first = second.lines().next().unwrap();
    assert!(!first.contains("\\n\\nstrand"), "{first}");
}
