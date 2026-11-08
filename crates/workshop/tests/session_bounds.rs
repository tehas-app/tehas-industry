//! What the session bounds of a pi: the shell it runs commands with, what
//! it leaves running once it stops, and a run that goes on past
//! `MW_PASS_MAX_AGE`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use testing::write_exe;
use tokio::sync::broadcast;
use workshop::line::Kind;
use workshop::pacer::{Input, Schedule};
use workshop::scrub::Scrub;
use workshop::session::{Session, Spec, pi_args};
use workshop::shell::PiShell;
use workshop::shift;
use workshop::store::Store;

const FACTORY: &str = "acme-web";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "workshop-bounds-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("log")).unwrap();
    Dir(d)
}

/// A pi that starts a process in the background and writes its pid and its
/// own mark, takes each prompt and never settles a run until it is asked
/// to abort it.
const STUCK_PI: &str = r#"#!/usr/bin/env bash
log=${FAKE_PI_LOG:?}
sleep 600 >/dev/null 2>&1 &
echo "$!" >"$log/.bg" && mv "$log/.bg" "$log/bg"
printf '%s\n' "${INDUSTRY_WORKSHOP_PI:-none}" >"$log/mark"
while IFS= read -r record; do
  printf '%s\n' "$record" >>"$log/records"
  case $record in
    *'"type":"prompt"'*) echo '{"type":"response","command":"prompt","success":true}' ;;
    *'"type":"abort"'*)
      echo '{"type":"response","command":"abort","success":true}'
      echo '{"type":"agent_settled"}' ;;
  esac
done
"#;

struct Running {
    dir: Dir,
    store: Arc<Store>,
    session: Session,
}

impl Running {
    fn log(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.0.join("log").join(name)).unwrap_or_default()
    }

    fn transcript(&self) -> String {
        std::fs::read_to_string(
            self.dir
                .0
                .join("state/transcripts")
                .join(format!("{FACTORY}.jsonl")),
        )
        .unwrap_or_default()
    }

    async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..200 {
            if done(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!(
            "timed out waiting for {what}: records {:?}, transcript {:?}",
            self.log("records"),
            self.transcript()
        );
    }
}

fn start(d: Dir, shell: Option<PiShell>, pass_max_age: Option<u32>) -> Running {
    let program = d.0.join("stuck-pi");
    write_exe(&program, STUCK_PI);
    let store = Arc::new(Store::open(&d.0.join("chat.db")).unwrap());
    let state = d.0.join("state");
    let spec = Spec {
        factory: FACTORY.to_string(),
        program,
        instance_env: None,
        args: pi_args(&state, "example-model"),
        env: vec![(
            "FAKE_PI_LOG".to_string(),
            d.0.join("log").display().to_string(),
        )],
        state,
        skills: d.0.join("skills"),
        scrub: Scrub::default(),
        passed: None,
        shell,
        pass_max_age,
    };
    let (notify, _) = broadcast::channel(64);
    let session = Session::start(
        spec,
        Arc::clone(&store),
        Schedule::default(),
        shift::millwright(8, 56000),
        notify,
    );
    Running {
        dir: d,
        store,
        session,
    }
}

/// Seconds since the epoch, `ahead` from now.
fn clock(ahead: i64) -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    i64::try_from(secs).unwrap() + ahead
}

/// Whether process `pid` has gone: no entry, or one only its parent still
/// has to reap.
fn gone(pid: &str) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(stat) => stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_stopped_pi_left_running_is_killed() {
    let r = start(dir(), None, None);
    r.until("the background pid", |r| !r.log("bg").is_empty())
        .await;
    let bg = r.log("bg").trim().to_owned();
    let mark = r.log("mark");
    assert!(mark.contains(&format!(".{FACTORY}.")), "{mark}");
    assert!(!gone(&bg));
    r.session.shutdown().await;
    r.until("the background process to go", |_| gone(&bg)).await;
    assert!(
        r.transcript().contains("killed what pi left running"),
        "{}",
        r.transcript()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pi_settings_name_the_shell_before_pi_starts() {
    let d = dir();
    let settings = d.0.join("agent/settings.json");
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    let r = start(d, Some(shell), None);
    r.until("pi to start", |r| !r.log("mark").is_empty()).await;
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(doc["shellPath"], "/usr/local/bin/industry-workshop");
    r.session.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_pi_starts_when_its_settings_cannot_name_the_shell() {
    let d = dir();
    let settings = d.0.join("settings.json");
    std::fs::write(&settings, "{not json").unwrap();
    let shell = PiShell {
        settings,
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    let r = start(d, Some(shell), None);
    r.until("the failed start", |r| {
        r.transcript().contains("pi did not start") && r.transcript().contains("not a JSON object")
    })
    .await;
    assert!(r.log("mark").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_past_the_pass_max_age_is_ended_once() {
    let r = start(dir(), None, Some(60));
    r.session.input(Input::Admin("what is stuck".into()));
    r.until("the prompt", |r| r.log("records").contains("what is stuck"))
        .await;
    // Within the age nothing is ended.
    r.session.input(Input::Tick(clock(30)));
    r.session.input(Input::Tick(clock(120)));
    r.until("the abort", |r| {
        r.log("records").contains(r#""type":"abort""#)
    })
    .await;
    r.until("the note", |r| {
        r.store
            .since(FACTORY, 0, 100)
            .unwrap()
            .iter()
            .any(|(_, l)| l.kind == Kind::Note && l.text.contains("MW_PASS_MAX_AGE"))
    })
    .await;
    // The run settled, so a later tick ends nothing more.
    r.session.input(Input::Tick(clock(240)));
    r.session.input(Input::Admin("and now".into()));
    r.until("the next prompt", |r| r.log("records").contains("and now"))
        .await;
    let aborts = r
        .log("records")
        .lines()
        .filter(|l| l.contains(r#""type":"abort""#))
        .count();
    assert_eq!(aborts, 1, "{}", r.log("records"));
    r.session.shutdown().await;
}
