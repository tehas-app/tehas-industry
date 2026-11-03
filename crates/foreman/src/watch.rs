//! What runs beside the sessions: the factory's events handed to its
//! session, its queue kept in step with GitHub, the App's token kept fresh
//! for pi's `gh`, and industry's status and token use for the landing page.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mcp::McpError;
use serde_json::{Value, json};

use crate::activity;
use crate::github::{self, Gh};
use crate::news::News;
use crate::pacer::Input;
use crate::scrub::Scrub;
use crate::store::Store;
use crate::web::{App, Sink};

/// How often the factory's events are read.
pub const WATCH_EVERY: Duration = Duration::from_secs(30);
/// How often the queue is synced when nothing asks for it sooner.
pub const SYNC_EVERY: Duration = Duration::from_secs(120);
/// How often industry's status is read for the landing page.
pub const STATUS_EVERY: Duration = Duration::from_secs(30);
/// How often the App's token is checked; it is renewed five minutes before
/// it expires, so this must be shorter than that.
pub const TOKEN_EVERY: Duration = Duration::from_secs(60);
const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// What the watch and the queue need of one factory.
pub struct Watched {
    pub name: String,
    pub repo: String,
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts: its allowed
    /// labellers and the chat's login.
    pub markers: BTreeSet<String>,
    pub mcp: Arc<mcp::Client>,
}

/// The note for a factory whose tehas has no events tool yet.
pub const NO_WATCH: &str =
    "The live watch is not available until the factory's tehas has factory_events";

/// Reads `f`'s events from the stored cursor every `WATCH_EVERY` and hands
/// those that are news to its session, a `done` as `Input::Done` so it is
/// acted on as a turn of its own. With no cursor kept yet, the first read
/// only takes the cursor: what happened before the chat ran is not news to
/// it.
pub async fn watch(app: Arc<App>, store: Arc<Store>, f: Arc<Watched>, sink: Arc<dyn Sink>) {
    let mut said = false;
    let mut news = News::default();
    let mut every = tokio::time::interval(WATCH_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let cursor = match store.cursor(&f.name) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("industry-foreman: {}: {e}", f.name);
                continue;
            }
        };
        let args = match &cursor {
            Some(c) => json!({"after": c}),
            None => json!({}),
        };
        let answer = match f.mcp.call("factory_events", args).await {
            Ok(a) => a,
            Err(McpError::Unavailable(_)) => {
                if !said {
                    app.note(&f.name, NO_WATCH);
                    said = true;
                }
                continue;
            }
            Err(e) => {
                eprintln!("industry-foreman: {}: factory_events: {e}", f.name);
                continue;
            }
        };
        let events = answer["events"].as_array().cloned().unwrap_or_default();
        let at = i64::try_from(github_app::now()).unwrap_or(i64::MAX);
        // Even a read that hands nothing over, so its lines are known.
        let fresh: Vec<&Value> = events.iter().filter(|e| news.is_news(e, at)).collect();
        if cursor.is_some() {
            for e in fresh {
                sink.input(if e["kind"] == "done" {
                    Input::Done(e.to_string())
                } else {
                    Input::Event(e.to_string())
                });
            }
        }
        let next = answer["next"]
            .as_str()
            .or_else(|| events.last().and_then(|e| e["cursor"].as_str()));
        if let Some(next) = next
            && let Err(e) = store.set_cursor(&f.name, next)
        {
            eprintln!("industry-foreman: {}: {e}", f.name);
        }
        if !events.is_empty()
            && let Some(wanted) = app.sync_wanted(&f.name)
        {
            wanted.notify_one();
        }
    }
}

/// Keeps `tehas:next` on what the queue rule picks for `f`: now, after
/// every move and event that asks, and every `SYNC_EVERY`. A sync that
/// fails changes no label, and the tab says the queue is paused and why.
pub async fn keep_queue(app: Arc<App>, store: Arc<Store>, gh: Arc<Gh>, f: Arc<Watched>) {
    let Some(wanted) = app.sync_wanted(&f.name) else {
        return;
    };
    loop {
        let synced = async {
            let order = store.order(&f.name)?;
            let r = github::sync(
                &gh,
                &f.mcp,
                &f.repo,
                &order,
                f.lanes,
                &f.reserved,
                &f.markers,
            )
            .await?;
            app.synced(&f.name, r.view, r.next, r.notes).await
        };
        if let Err(why) = synced.await {
            eprintln!("industry-foreman: {}: queue paused: {why}", f.name);
            app.paused(&f.name, why);
        }
        tokio::select! {
            () = wanted.notified() => {}
            () = tokio::time::sleep(SYNC_EVERY) => {}
        }
    }
}

/// Keeps pi's `gh` configuration in `dir` on a fresh installation token,
/// and tells `scrub` each one before pi can read it.
pub async fn keep_token(gh: Arc<Gh>, dir: PathBuf, scrub: Scrub) {
    let mut written = String::new();
    loop {
        match gh.token().await {
            Ok(t) if t != written => {
                scrub.rotate(&t);
                match github::write_gh_config(&dir, &t) {
                    Ok(()) => written = t,
                    Err(e) => eprintln!("industry-foreman: {}: {e}", dir.display()),
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("industry-foreman: the App's token: {e}"),
        }
        tokio::time::sleep(TOKEN_EVERY).await;
    }
}

/// How to ask industry for something: through the gate, as
/// `<program> <args...> <verb> --json`.
#[derive(Debug, Clone)]
pub struct Gate {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// What the gate prints for `verb`, once.
async fn ask(gate: &Gate, verb: &str) -> Result<Value, String> {
    let mut command = tokio::process::Command::new(&gate.program);
    command
        .args(&gate.args)
        .args([verb, "--json"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let out = tokio::time::timeout(STATUS_TIMEOUT, command.output())
        .await
        .map_err(|_| "the gate did not answer in time".to_owned())?
        .map_err(|e| format!("{}: {e}", gate.program.display()))?;
    if !out.status.success() {
        return Err(format!("the gate's {verb} exited {}", out.status));
    }
    serde_json::from_slice(&out.stdout).map_err(|_| format!("the gate's {verb} is not JSON"))
}

/// Industry's status once, as the gate prints it.
pub async fn status_once(gate: &Gate) -> Result<Value, String> {
    ask(gate, "status").await
}

/// The token use once, as the gate prints it. An older gate refuses the
/// verb, which is a failed read like any other.
pub async fn usage_once(gate: &Gate) -> Result<Value, String> {
    ask(gate, "usage").await
}

/// Reads industry's status every `STATUS_EVERY` for the landing page. A
/// failed read keeps the last one.
pub async fn keep_status(app: Arc<App>, gate: Gate) {
    loop {
        match status_once(&gate).await {
            Ok(v) => app.set_status(v),
            Err(e) => eprintln!("industry-foreman: industry status: {e}"),
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// Reads the token use every `STATUS_EVERY` for the landing page, apart from
/// the status so neither can touch the other. A failed read keeps the last
/// one, and its age shows it.
pub async fn keep_usage(app: Arc<App>, gate: Gate) {
    loop {
        let at = i64::try_from(github_app::now()).unwrap_or(i64::MAX);
        let read = usage_once(&gate).await;
        if let Err(e) = read.and_then(|v| app.set_usage(v, at)) {
            eprintln!("industry-foreman: token use: {e}");
            app.usage_failed();
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// How long to wait before opening the live stream again after it ends.
const LIVE_AGAIN: Duration = Duration::from_secs(5);
/// How long to wait after a gate refused the stream: an older gate, which
/// only an upgrade changes.
const LIVE_REFUSED_AGAIN: Duration = Duration::from_secs(600);
/// The gate's exit code for a request it will never allow.
const REFUSED: i32 = 77;

/// Keeps the gate's `live --json` open and hands each line to the page. The
/// gate ends it after an hour, and an older gate refuses it; either way it is
/// opened again after `LIVE_AGAIN`, so one stream at a time, never a storm.
pub async fn keep_live(app: Arc<App>, gate: Gate) {
    loop {
        let wait = match live_once(&app, &gate).await {
            Ok(Some(REFUSED)) => {
                eprintln!("industry-foreman: live tokens: the gate refuses live --json");
                LIVE_REFUSED_AGAIN
            }
            Ok(Some(code)) => {
                eprintln!("industry-foreman: live tokens: the gate's live --json exited {code}");
                LIVE_AGAIN
            }
            Ok(None) => LIVE_AGAIN,
            Err(e) => {
                eprintln!("industry-foreman: live tokens: {e}");
                LIVE_AGAIN
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// One `live --json` stream, read to its end: `None` when it ended well,
/// else the gate's exit code.
async fn live_once(app: &App, gate: &Gate) -> Result<Option<i32>, String> {
    use tokio::io::AsyncBufReadExt;
    let mut child = tokio::process::Command::new(&gate.program)
        .args(&gate.args)
        .args(["live", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", gate.program.display()))?;
    let out = child.stdout.take().ok_or("the gate has no output")?;
    let mut lines = tokio::io::BufReader::new(out).lines();
    // A line a second is promised; none for this long is a stream that hangs.
    while let Some(line) = tokio::time::timeout(STATUS_TIMEOUT, lines.next_line())
        .await
        .map_err(|_| "the gate's live stream went quiet".to_owned())?
        .map_err(|e| format!("the gate's live stream: {e}"))?
    {
        let at = i64::try_from(github_app::now()).unwrap_or(i64::MAX);
        let v: Value = serde_json::from_str(&line)
            .map_err(|_| "a line of the gate's live stream is not JSON".to_owned())?;
        app.set_live(&v, at)?;
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok((!status.success()).then(|| status.code().unwrap_or(-1)))
}

/// Reads millwright's actions from its memory at `memory` every
/// `STATUS_EVERY` for the landing page, off the async threads: SQLite
/// blocks. A failed read keeps the last one, and the page says why.
pub async fn keep_activity(app: Arc<App>, memory: PathBuf) {
    let memory: Arc<Path> = memory.into();
    loop {
        let factories = app.known_factories();
        let path = Arc::clone(&memory);
        let read = tokio::task::spawn_blocking(move || activity::read(&path, &factories))
            .await
            .unwrap_or_else(|e| Err(format!("read: {e}")));
        match read {
            Ok(acts) => app.set_activity(acts),
            Err(e) => {
                eprintln!("industry-foreman: millwright activity: {e}");
                app.activity_failed(e);
            }
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}
