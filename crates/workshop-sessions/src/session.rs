//! One pi process per factory: started, fed what the pacer says, read, and
//! started again when it stops.
//!
//! The session is the only writer to pi's stdin. The records pi writes go
//! to `<state>/transcripts/<factory>.jsonl`, with known secrets taken out
//! (`scrub`) and the streaming ones left out (`streaming`); only the lines a
//! turn gives (`rpc::Turn`) reach the store and the page, and they and a
//! sender's answer also have what looks secret hidden
//! (`Known::clean_and_mask`): pi reads tokens no one told the workshop of.
//!
//! The session also carries out a shift change, once the pacer asks for one:
//! the handover turn gives no lines, and the next pi starts from it.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncWrite;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};
use wire::Beat;

use crate::ask::Waits;
use crate::leftovers;
use crate::line::{Kind, Line};
use crate::pacer::{Action, Input, Pacer, Schedule};
use crate::rpc::{self, FromPi, ToPi, Turn};
use crate::scratch;
use crate::shell::PiShell;
use crate::shift::{self, NO_HANDOVER, NOTHING_TO_HAND_OVER, Shift, ShiftEnd, ToolSize};
use net::now;

/// The rules and the voice pi is given, beside the skill.
pub const SYSTEM: &str = include_str!("system.md");

/// What asks pi to end the run going now, as one record.
const ABORT: &str = "{\"type\":\"abort\"}\n";

/// How many of the factory's last lines a new pi is told.
pub const RECENT: u32 = 30;

/// The most characters of the factory's last lines a new pi is told, as
/// `HANDOVER_MAX` bounds the handover. A long line counts at its cut length.
pub const RESUME_MAX: usize = 12000;
/// The most characters of one line a new pi is told; the rest is cut.
pub const RESUME_LINE_MAX: usize = 1500;
/// Ends a line cut to `RESUME_LINE_MAX`.
pub const RESUME_CUT: &str = "[cut: the rest of this line is left out]";
/// Opens the factory's last lines for a new pi.
pub const RESUME_HEAD: &str = "Where you left off: the chat's last lines, oldest first. \
                               Carry on from them; do not repeat what was already said.\n";

/// How often the pacer hears the clock.
const TICK: Duration = Duration::from_secs(30);

/// What of industry-workshop's own environment pi gets. Nothing else: whatever
/// the service was started with is not pi's to read. `TMPDIR` is not the
/// service's either: pi gets its scratch on disk (`scratch::dir`), as the
/// container's `/tmp` is memory.
const KEPT_ENV: [&str; 4] = ["PATH", "HOME", "USER", "LANG"];

/// The values of `KEPT_ENV`, and of nothing else: [`KeptEnv::read`] is the
/// only way to make one. A session is given it and reads no environment
/// itself.
#[derive(Clone)]
pub struct KeptEnv(Vec<(&'static str, String)>);

impl KeptEnv {
    /// Asks `read` for each of `KEPT_ENV` once, and for no other name. One
    /// `read` has no value for is left out. The caller reads the process one
    /// name at a time (`std::env::var`): `std::env::vars` panics when any
    /// variable is not Unicode, one pi never gets among them.
    pub fn read(read: impl Fn(&str) -> Option<String>) -> KeptEnv {
        KeptEnv(
            KEPT_ENV
                .iter()
                .filter_map(|k| read(k).map(|v| (*k, v)))
                .collect(),
        )
    }
}

/// How the note on a message not sent again begins. The summary leaves the
/// note out, as it does the message: it names the message.
const NOT_SENT_AGAIN: &str = "Millwright stopped twice while handling your message";
/// How many messages without an answer the note at a start names.
const LEFT_NAMED: usize = 5;
/// How long before the start, in seconds, a message without an answer may
/// have been posted for the chat and the session to be told of it: 7 days.
/// An older one is marked for whoever asks, and no more.
const LEFT_TOLD: i64 = 7 * 24 * 3600;
/// What a new pi is told below a sender's message that a restart left without
/// an answer.
const LEFT_UNANSWERED: &str = "[The workshop started again before this message was answered, \
     and its sender is told so. The turn that had it may have done a part of what it asks. \
     Do not take it up again unasked.]";
/// The note for a message pi answered with a failure.
const REFUSED: &str =
    "Millwright could not take the last message. If it was yours, please send it again.";
/// The answer a sender reads when pi took no run for its message.
const NOT_READ: &str = "pi did not take this message, so no turn answered it. Send it again later.";
/// The note for a first prompt pi refused. Shown once a shift: it goes again
/// on each tick until pi takes it.
const FIRST_REFUSED: &str =
    "Millwright could not take the first prompt of its shift, and will try again.";

/// How to run one factory's pi.
#[derive(Clone)]
pub struct Spec {
    pub factory: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    /// pi's environment beside the [`KeptEnv`] given to `Session::start`. No
    /// secret goes here or in `args`: pi's tools read both.
    pub env: Vec<(String, String)>,
    /// The millwright's login and the factory's bot's, which each pi is told
    /// as they stand at its start ([`app_logins`]).
    pub logins: [AppLogin; 2],
    /// The state directory: `system.md`, `transcripts/` and `shifts/` are
    /// written here, and pi's scratch is `tmp/<factory>` in it.
    pub state: PathBuf,
    /// Where pi's skills are, with the `COMMIT` file that says which they are.
    pub skills: PathBuf,
    /// The secrets to keep out of the transcript, the stored lines, the
    /// shift records and the handover.
    pub scrub: redact::Known,
    /// Told of each pass that settles, for the line's record.
    pub passed: Option<mpsc::UnboundedSender<Passed>>,
    /// The shell pi is to run commands with, set in its settings before each
    /// start; a pi whose settings cannot name it does not start. `None`
    /// leaves pi's settings alone.
    pub shell: Option<PiShell>,
    /// `MW_PASS_MAX_AGE` in seconds: a run open longer than this is ended,
    /// so the next pass can start. `None` never ends one.
    pub pass_max_age: Option<u32>,
    /// The agent's socket, where pi runs as a user of its own (DS2 3.6):
    /// the session then starts no program. It writes one line on the
    /// socket ([`agent_line`]) and talks to the pi the agent's unit starts
    /// on the same stream. `None` starts `program` itself, as the
    /// workshop's own user.
    pub agent: Option<AgentLaunch>,
}

/// pi started by the agent's unit, on the agent's socket.
#[derive(Debug, Clone)]
pub struct AgentLaunch {
    /// The socket the agent's unit listens on, which the workshop's user
    /// alone may open.
    pub socket: PathBuf,
    /// The model pi is started with.
    pub model: String,
}

/// The names of pi's environment that the agent's line carries, and no
/// other: the workshop's home, its user, its scratch, its chat and the
/// files that hold its secrets stay behind. The agent gives pi its own
/// home, scratch and key in their place.
pub const AGENT_ENV: [&str; 15] = [
    "PATH",
    "LANG",
    "MW_FACTORY",
    "MW_REACH",
    "MW_WATCHED",
    "MW_MCP_URL",
    "MW_REPO",
    "MW_BACKLOG",
    "MW_COMPONENTS",
    "MW_MILLWRIGHT_LOGIN",
    "MW_FACTORY_LOGIN",
    "MW_SKILLS_COMMIT",
    // No workshop of this release gives it. One that started before an upgrade
    // put this program here does, until it starts again.
    "INDUSTRY_WORKSHOP_LISTEN",
    leftovers::MARK_ENV,
    crate::shell::BOUND_ENV,
];

/// The longest line the agent reads, its newline included.
pub const AGENT_LINE_MAX: usize = 64 << 10;

/// The longest value of one name on the agent's line.
const AGENT_VALUE_MAX: usize = 4096;

/// What the agent's line says: pi's model, and its environment of the
/// listed names, among them `MW_FACTORY`, the factory's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentStart {
    pub model: String,
    pub env: BTreeMap<String, String>,
}

impl AgentStart {
    /// The factory pi is started for.
    pub fn factory(&self) -> &str {
        self.env.get("MW_FACTORY").map_or("", String::as_str)
    }
}

/// The one line the workshop writes on the agent's socket: pi's model and
/// the listed names of `env` ([`AGENT_ENV`]), as one line of JSON. A name
/// given twice keeps its last value, as a command's environment does.
pub fn agent_line(model: &str, env: &[(String, String)]) -> String {
    let env: BTreeMap<&str, &str> = env
        .iter()
        .filter(|(name, _)| AGENT_ENV.contains(&name.as_str()))
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let mut line = serde_json::json!({ "model": model, "env": env }).to_string();
    line.push('\n');
    line
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentWire {
    model: String,
    env: BTreeMap<String, String>,
}

/// The agent's reading of the workshop's line. Err, in plain words: the
/// line is longer than [`AGENT_LINE_MAX`], is not the one line of JSON of
/// that shape, names a model that is not one word, a name outside
/// [`AGENT_ENV`], a value with a NUL or longer than the bound, or no
/// factory by its name.
pub fn read_agent_line(line: &str) -> Result<AgentStart, String> {
    if line.len() > AGENT_LINE_MAX {
        return Err(format!("the line is longer than {AGENT_LINE_MAX} bytes"));
    }
    let text = line.strip_suffix('\n').unwrap_or(line);
    if text.contains('\n') {
        return Err("the line is more than one line".into());
    }
    let wire: AgentWire =
        serde_json::from_str(text).map_err(|e| format!("the line does not read: {e}"))?;
    let model = wire.model;
    if model.is_empty() || model.len() > 200 || !model.chars().all(|c| c.is_ascii_graphic()) {
        return Err(format!("the model {model:?} is not one word"));
    }
    for (name, value) in &wire.env {
        if !AGENT_ENV.contains(&name.as_str()) {
            return Err(format!("{name} is not a name the agent's pi is given"));
        }
        if value.contains('\0') || value.len() > AGENT_VALUE_MAX {
            return Err(format!("{name}'s value is not one the agent's pi is given"));
        }
    }
    let start = AgentStart {
        model,
        env: wire.env,
    };
    if !settings::is_name(start.factory()) {
        return Err(format!(
            "MW_FACTORY {:?} is not a factory's name",
            start.factory()
        ));
    }
    Ok(start)
}

/// The one line the agent itself writes on the stream before pi's, for a
/// person to read in the chat: why it starts no pi, or what pi will miss.
pub fn agent_told_line(why: &str) -> String {
    format!("{}\n", serde_json::json!({ AGENT_TELLS: why }))
}

const AGENT_TELLS: &str = "industry-workshop";

/// What the agent tells, where `raw` is its line.
pub fn agent_told(raw: &str) -> Option<String> {
    if !raw.starts_with("{\"industry-workshop\":") {
        return None;
    }
    let mut told: BTreeMap<String, String> = serde_json::from_str(raw).ok()?;
    told.remove(AGENT_TELLS)
}

/// A millwright pass that settled, and the shift it ran in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passed {
    pub factory: String,
    pub at: i64,
    pub shift: Option<queue::line::Shift>,
    /// The merge guard's holds on the pass's day; none when the count could
    /// not be read.
    pub holds: Option<queue::line::Holds>,
}

/// pi's arguments: RPC mode, the system prompt from `<state>/system.md`,
/// and the model. No session file: the transcript is industry-workshop's, and a
/// restarted pi is told where it left off.
pub fn pi_args(state: &Path, model: &str) -> Vec<String> {
    vec![
        "--mode".into(),
        "rpc".into(),
        "--no-session".into(),
        "--append-system-prompt".into(),
        state.join("system.md").display().to_string(),
        "--model".into(),
        model.into(),
    ]
}

/// Where a factory's pi reaches the factory. It reaches the models through
/// the relay its `models.json` names, with no key, and the code host through
/// the verbs of `industry-millwright`, with no login: those act on the
/// repositories named here, and on no other.
#[derive(Debug, Clone)]
pub struct Reach {
    /// The factory's MCP server.
    pub mcp_url: String,
    /// Its key, a file of mode 600; the skill's adapter reads it.
    pub mcp_key_file: PathBuf,
    /// The factory's repository, `owner/name`.
    pub repo: String,
    /// The backlog's repository, where the factory's settings name one.
    pub backlog: Option<String>,
    /// The components, as `MW_COMPONENTS` lists them, where they are set.
    pub components: Option<String>,
}

/// The App's login as the workshop knows it now: empty until it is read, and
/// from then on the same in every copy, so who holds one reads it when it
/// asks and not as it stood at the start. It holds the login as
/// `<slug>[bot]`: a site may answer `Identity::me` with the bare slug, and
/// the millwright's verbs read an App's pull requests by the suffixed word
/// alone, a bare one as a person's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppLogin(Arc<OnceLock<String>>);

impl AppLogin {
    /// Keeps `login` as the one read, as `<slug>[bot]`: whether the site
    /// said the suffix or not, the word is the same and never doubled. The
    /// first read stands; an empty login is not learned.
    pub fn learn(&self, login: &str) {
        let slug = queue::login::login_slug(login);
        if !slug.is_empty() {
            let _ = self.0.set(queue::login::bot_login(slug));
        }
    }
}

impl std::ops::Deref for AppLogin {
    type Target = str;
    fn deref(&self) -> &str {
        self.0.get().map_or("", String::as_str)
    }
}

impl From<&str> for AppLogin {
    fn from(login: &str) -> AppLogin {
        AppLogin(Arc::new(OnceLock::from(login.to_owned())))
    }
}

/// The logins pi is told once the workshop knows the app's (`GET /app`):
/// `MW_MILLWRIGHT_LOGIN`, its own, and `MW_FACTORY_LOGIN`, the factory's bot.
/// The factory's is the same app's unless the factory has one of its own
/// (`[adapter]` in its `factory.toml`), whose login the settings name.
pub fn app_logins(login: &str, factory: &str) -> [(String, String); 2] {
    [
        ("MW_MILLWRIGHT_LOGIN".to_owned(), login.to_owned()),
        ("MW_FACTORY_LOGIN".to_owned(), factory.to_owned()),
    ]
}

/// Where the install puts pi's skills, under pi's home. The caller reads
/// `HOME` once, at the edge, and passes it: the builders read no process
/// value.
pub fn skills_dir(home: &Path) -> PathBuf {
    pi_agent_dir(home).join("skills")
}

/// pi's settings, where the session names the shell pi runs commands with.
pub fn pi_settings(home: &Path) -> PathBuf {
    pi_agent_dir(home).join("settings.json")
}

fn pi_agent_dir(home: &Path) -> PathBuf {
    home.join(".pi/agent")
}

/// pi's environment for `factory`: the skill's settings for the chat. It
/// names the files that hold secrets and holds none: anything here can be
/// printed by pi's tools.
pub fn pi_env(factory: &str, reach: &Reach) -> Vec<(String, String)> {
    let mut env = vec![
        ("MW_FACTORY".to_string(), factory.to_string()),
        ("MW_REACH".to_string(), "mcp".to_string()),
        // The chat keeps the watch, so the skill's `factory follow` stops.
        ("MW_WATCHED".to_string(), "1".to_string()),
        ("MW_MCP_URL".to_string(), reach.mcp_url.clone()),
        (
            "MW_MCP_KEY_FILE".to_string(),
            reach.mcp_key_file.display().to_string(),
        ),
        // pi runs the item verbs bare, with no script that loads settings
        // first, and they read these three from their environment alone.
        ("MW_REPO".to_string(), reach.repo.clone()),
    ];
    for (name, value) in [
        ("MW_BACKLOG", &reach.backlog),
        ("MW_COMPONENTS", &reach.components),
    ] {
        env.extend(value.iter().map(|v| (name.to_string(), v.clone())));
    }
    env
}

/// A sender's message without an answer, as [`Keep::leave_unanswered`] finds
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    /// The number of its line.
    pub id: i64,
    pub sender: String,
    /// When it was posted.
    pub at: i64,
}

/// What a session keeps: its lines and the answers to senders, the waits
/// its replies named, and each pi's shift with its skill reads and the merge
/// guard's holds. A trait, so the sessions do not own the store: the store
/// implements it, and a test can stand in.
pub trait Keep: Send + Sync {
    /// A new pi's shift, which runs the skills of `skills` and of each
    /// other repository of `repos` at its commit. Its row stays open when pi
    /// crashes: no `ended` is how a crash shows.
    fn open_shift(
        &self,
        factory: &str,
        started: i64,
        skills: Option<&str>,
        repos: &BTreeMap<String, String>,
    ) -> Result<i64, String>;

    /// Ends shift `id` at `ended`, with why and how long it ran.
    fn close_shift(&self, id: i64, end: &ShiftEnd, ended: i64) -> Result<(), String>;

    /// Counts one read of the skill file at `path` in `shift`.
    fn add_skill_read(&self, shift: i64, path: &str) -> Result<(), String>;

    /// Counts one command the merge guard held in `factory`'s session on
    /// `day`.
    fn add_guard_hold(&self, factory: &str, day: &str) -> Result<(), String>;

    /// How many commands the merge guard held in `factory`'s session on
    /// `day`.
    fn guard_holds(&self, factory: &str, day: &str) -> Result<u32, String>;

    /// Keep `line` of `factory`, and return its sequence number. Numbers grow
    /// across all factories, so a page asks for what came after the last one
    /// it has.
    fn append(&self, factory: &str, line: &Line) -> Result<i64, String>;

    /// Keeps `answer` as the reply to the sender's message whose line is
    /// `id`. The first answer stays: a message is answered by the turn that
    /// took it.
    fn set_answer(&self, factory: &str, id: i64, answer: &str) -> Result<(), String>;

    /// Marks each sender's message to `factory` that has neither an answer
    /// nor the mark as one that was not answered, at `at`, and keeps the line
    /// `note` makes of them, given oldest first, if it makes one: all of it
    /// or nothing. With no such message nothing is written.
    fn leave_unanswered(
        &self,
        factory: &str,
        at: i64,
        note: &dyn Fn(&[Left]) -> Option<Line>,
    ) -> Result<(), String>;

    /// The senders' messages among the last `limit` lines of `factory` that
    /// [`Keep::leave_unanswered`] marked, each with when it was marked.
    fn unanswered(&self, factory: &str, limit: u32) -> Result<Vec<(Line, i64)>, String>;

    /// The last `limit` lines of `factory`, oldest first: what a restarted
    /// pi is told it said.
    fn recent(&self, factory: &str, limit: u32) -> Result<Vec<Line>, String>;

    /// What the reports say waits on the administrator, and the press that
    /// took a row. Held in the store because the session that reads the
    /// reports and the server that serves the page share the store and
    /// nothing else: a second copy would be a second answer.
    fn waits(&self, factory: &str) -> Result<Waits, String>;

    /// Keeps `w` as what waits on the administrator in `factory`.
    fn set_waits(&self, factory: &str, w: &Waits) -> Result<(), String>;
}

/// The UTC day of `at`, in seconds since the epoch, as `YYYY-MM-DD`: the day
/// the merge guard's holds are counted by.
pub fn day(at: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(at, 0).map(|t| t.format("%Y-%m-%d").to_string())
}

/// What a factory's session is handed. A trait, so tests can stand in for
/// pi.
pub trait Sink: Send + Sync {
    fn input(&self, i: Input);
}

impl Sink for Session {
    fn input(&self, i: Input) {
        Session::input(self, i);
    }
}

/// A running session. Dropping it stops the session and its pi.
pub struct Session {
    tx: mpsc::UnboundedSender<Input>,
    stop: mpsc::UnboundedSender<oneshot::Sender<()>>,
}

impl Session {
    /// Starts pi for `spec.factory` and the task that keeps it. Must be
    /// called within a tokio runtime. New lines go to `store`, and each new
    /// line's sequence number is announced on `notify`. `kept_env` is what
    /// each pi gets of the workshop's environment, read once by the caller.
    pub fn start(
        spec: Spec,
        kept_env: KeptEnv,
        store: Arc<dyn Keep>,
        schedule: Schedule,
        shift: Shift,
        notify: broadcast::Sender<(String, i64)>,
    ) -> Session {
        // The messages that waited were in the last process's memory alone,
        // so no turn answers them any more.
        let at = now();
        if let Err(e) = store.leave_unanswered(&spec.factory, at, &|left| left_note(left, at)) {
            eprintln!("industry-workshop: {}: {e}", spec.factory);
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let (pi_tx, pi_rx) = mpsc::unbounded_channel();
        let (stop, stop_rx) = mpsc::unbounded_channel();
        // A restart is no fresh start: what the last process wrote still
        // counts, or a workshop that keeps restarting would never fail.
        let before = read_beat(&beat_path(&spec.state, &spec.factory));
        let beat = carried(before, now());
        let keeper = Keeper {
            spec,
            kept_env,
            store,
            notify,
            pacer: Pacer::new(schedule, shift),
            child: None,
            stdin: None,
            agent_up: false,
            reader: None,
            generation: 0,
            turn: Turn::default(),
            shift_id: None,
            skills_commit: None,
            skill_repos: BTreeMap::new(),
            calls: HashMap::new(),
            transcript: None,
            pi_tx,
            pi_rx,
            first_prompt: shift.first_prompt,
            handing_over: false,
            handover: None,
            first: None,
            first_out: None,
            first_refused: false,
            unsettled: Vec::new(),
            stopped_on: Vec::new(),
            heard: false,
            agent_told: None,
            dropped: Vec::new(),
            steers: Vec::new(),
            queue: Vec::new(),
            stop_rx,
            beat,
            waited: before.and_then(|b| b.waiting),
            beat_written: None,
            turn_refused: false,
            mark: None,
            named: false,
            run_since: None,
            run_ended: false,
        };
        tokio::spawn(keeper.run(rx));
        tokio::spawn(ticker(tx.downgrade()));
        Session { tx, stop }
    }

    /// Stops pi in order, as a shift's end does, and returns once it is
    /// down: its stdin closes, it has `STOP_GRACE_SECONDS` to exit, and only
    /// then is it killed. What pi writes meanwhile is still read, so it never
    /// writes into a closed pipe. The session takes nothing after this.
    pub async fn shutdown(&self) {
        let (done, wait) = oneshot::channel();
        if self.stop.send(done).is_ok() {
            let _ = wait.await;
        }
    }

    pub fn input(&self, i: Input) {
        // The keeper ends only when the session is dropped, so a send
        // cannot fail while `self` is alive.
        let _ = self.tx.send(i);
    }
}

/// Sends the clock to the pacer every `TICK`, the first a `TICK` after the
/// start, until the session is gone.
async fn ticker(tx: mpsc::WeakUnboundedSender<Input>) {
    let mut every = tokio::time::interval_at(tokio::time::Instant::now() + TICK, TICK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let Some(tx) = tx.upgrade() else { return };
        if tx.send(Input::Tick(now())).is_err() {
            return;
        }
    }
}

/// One record from pi's stdout, or `None` when it closed, tagged with the
/// process it came from.
type FromChild = (u64, Option<String>);

struct Keeper {
    spec: Spec,
    kept_env: KeptEnv,
    store: Arc<dyn Keep>,
    notify: broadcast::Sender<(String, i64)>,
    pacer: Pacer,
    child: Option<Child>,
    /// pi's input: its stdin, or the writing half of the agent's stream.
    stdin: Option<Box<dyn AsyncWrite + Send + Unpin>>,
    /// Whether a pi on the agent's socket is up: it has no child here.
    agent_up: bool,
    /// The task that reads pi's output, ended where the agent's stream is
    /// closed, so the agent hears it.
    reader: Option<JoinHandle<()>>,
    /// This pi's row in the store's `shifts`, if it could be written.
    shift_id: Option<i64>,
    /// The skills this pi started with, if the commit is known.
    skills_commit: Option<String>,
    /// The commit of each other repository whose skills this pi started
    /// with, by repository.
    skill_repos: BTreeMap<String, String>,
    /// The head of each tool call this pi started and has not ended, by id.
    calls: HashMap<String, String>,
    /// Counts the processes started, so a record of an earlier one is not
    /// taken for the current one's.
    generation: u64,
    turn: Turn,
    transcript: Option<File>,
    pi_tx: mpsc::UnboundedSender<FromChild>,
    pi_rx: mpsc::UnboundedReceiver<FromChild>,
    /// What goes first in the first prompt after a shift change.
    first_prompt: &'static str,
    /// The turn running is the handover: it gives no lines, and nothing
    /// settles, since it may have read a steer it will not answer.
    handing_over: bool,
    /// The last thing the outgoing agent said in that turn.
    handover: Option<String>,
    /// What a new pi is told before the last chat lines, kept until a pi
    /// settles it: one that dies or refuses before that leaves it for the
    /// next try.
    first: Option<String>,
    /// The whole prompt `first` went in, from its sending until pi answers
    /// for it. Only that prompt's settle takes `first`.
    first_out: Option<String>,
    /// This shift's chat has the note on a refused first prompt.
    first_refused: bool,
    /// The administrator's messages no pi has settled, whether a pi has them
    /// yet or not. A pi that stops before settling may not have read them,
    /// so they go to the next one (spec: a message is never dropped). One the
    /// pacer still owes an ask stays here until that ask has settled. The
    /// summary leaves these out: the message itself follows it.
    unsettled: Vec<String>,
    /// Those a pi stopped on, having taken what it was last given. One that
    /// stops a second pi may be what stops pi, so it is not sent a third
    /// time, and the chat says so.
    stopped_on: Vec<String>,
    /// pi took a prompt or a steer since it last settled. A pi that stops
    /// with this unset read nothing, so no message stopped it.
    heard: bool,
    /// What the agent itself last told the chat.
    agent_told: Option<String>,
    /// Those not sent again. Their stored lines are left out of every
    /// summary while they are among the recent lines, so no later pi reads
    /// them either.
    dropped: Vec<String>,
    /// The messages sent as steers since the messages last settled, and
    /// whether pi has answered each. pi queues a steer that reaches it as
    /// its run settles, and no step reads it until a run starts, so a
    /// settle does not settle a steer pi may still hold.
    steers: Vec<(String, bool)>,
    /// The steers pi's latest queue update says it holds.
    queue: Vec<String>,
    /// Asks the keeper to stop pi and end, and is answered once it has.
    stop_rx: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    /// What the loop's liveness check reads of this session, and what was
    /// last written of it.
    beat: Beat,
    /// Since when a message has waited, as the last process wrote it. That
    /// message is not among `unsettled`, so this holds until a prompt
    /// settles, which the new pi answered with the recent lines.
    waited: Option<i64>,
    beat_written: Option<Beat>,
    /// pi refused the prompt whose settle is being fed: no pass ran.
    turn_refused: bool,
    /// The mark the current pi and all it starts carry (`leftovers`).
    mark: Option<String>,
    /// The current pi was told the App's login.
    named: bool,
    /// When the run going now was prompted, if one is.
    run_since: Option<i64>,
    /// That run was told to end for its age.
    run_ended: bool,
}

/// The liveness file at `path`, or `None` when it is missing or does not
/// parse.
pub fn read_beat(path: &Path) -> Option<Beat> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// The beat a session starts with at `now`, after the one the last process
/// left, if any: its last pass and its oldest wait carry over, and so does
/// its start while no pass has ended since.
pub fn carried(before: Option<Beat>, now: i64) -> Beat {
    let Some(b) = before else {
        return Beat {
            started: now,
            pass: None,
            waiting: None,
        };
    };
    Beat {
        started: if b.pass.is_none() {
            b.started.min(now)
        } else {
            now
        },
        pass: b.pass,
        waiting: b.waiting,
    }
}

/// Where the session of `factory` keeps its [`Beat`] under `state`.
pub fn beat_path(state: &Path, factory: &str) -> PathBuf {
    state.join("liveness").join(format!("{factory}.json"))
}

impl Keeper {
    async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Input>) {
        match self.prepare() {
            Ok(()) => {
                let first = self.spawn_input(false);
                self.feed(first).await;
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
                self.note(&format!(
                    "Millwright could not start: {e}. A person needs to fix this and restart industry-workshop."
                ));
                // Inputs are still taken and dropped, so the caller is not
                // told the session is gone by a failing send.
                while rx.recv().await.is_some() {}
                return;
            }
        }
        self.write_beat();
        loop {
            tokio::select! {
                i = rx.recv() => match i {
                    Some(i) => {
                        if let Input::Admin(m) = &i {
                            self.unsettled.push(m.clone());
                        }
                        if let Input::Tick(at) = &i {
                            self.end_old_run(*at).await;
                            if !self.named && !self.spec.logins[0].is_empty() {
                                self.pacer.renew();
                            }
                        }
                        self.feed(i).await;
                    }
                    None => break,
                },
                Some((generation, record)) = self.pi_rx.recv() => {
                    if generation == self.generation {
                        self.on_pi(record).await;
                    }
                }
                Some(done) = self.stop_rx.recv() => {
                    self.stop().await;
                    let _ = done.send(());
                    return;
                }
            }
            self.write_beat();
        }
        // The child is killed when it is dropped.
    }

    /// Writes the liveness file when what it says changed. A file that
    /// cannot be written is logged: the loop then reads an old one, or none,
    /// and reports the session as failing, which is the side to fail on.
    fn write_beat(&mut self) {
        if self.unsettled.is_empty() {
            self.beat.waiting = self.waited;
        } else if self.beat.waiting.is_none() {
            self.beat.waiting = Some(now());
        }
        if self.beat_written == Some(self.beat) {
            return;
        }
        let path = beat_path(&self.spec.state, &self.spec.factory);
        let text = serde_json::to_string(&self.beat).expect("a beat is JSON");
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| settings::write_atomic(&path, text.as_bytes(), 0o644));
        match written {
            Ok(()) => self.beat_written = Some(self.beat),
            Err(e) => eprintln!("industry-workshop: {}: {e}", path.display()),
        }
    }

    /// The system prompt, the transcript and the scratch, before any pi
    /// starts: a session that cannot keep its transcript, or has no scratch
    /// on disk, does not run. What scratch an earlier service left is
    /// removed: no pi of this session is running yet.
    fn prepare(&mut self) -> Result<(), String> {
        // A pi of the agent's unit has its scratch of the agent's own,
        // which the agent empties at each start: the workshop's is none.
        if self.spec.agent.is_none() {
            let scratch = scratch::dir(&self.spec.state, &self.spec.factory);
            scratch::make(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
            self.empty_scratch("left by an earlier start");
        }
        let state = &self.spec.state;
        let dir = state.join("transcripts");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        write_system(state)?;
        let path = dir.join(format!("{}.jsonl", self.spec.factory));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        self.transcript = Some(file);
        Ok(())
    }

    /// Starts pi and says what the pacer should hear of it: `Resumed` with
    /// the recent lines when there are any, `Up` when there are none, and
    /// `Down` when it would not start.
    fn spawn_input(&mut self, restarted: bool) -> Input {
        // Read before the restart note is added: the note is not news to pi.
        let summary = self.summary();
        self.spawn_with(summary, restarted)
    }

    fn spawn_with(&mut self, summary: Option<String>, restarted: bool) -> Input {
        if let Err(e) = self.spawn() {
            self.record(
                &serde_json::json!({ "industry-workshop": "pi did not start", "error": e }),
            );
            return Input::Down(now());
        }
        if restarted {
            self.note("Millwright stopped unexpectedly and was restarted.");
        }
        match (self.first.clone(), summary) {
            (Some(f), Some(s)) => Input::Resumed(format!("{f}\n\n{s}")),
            (Some(t), None) | (None, Some(t)) => Input::Resumed(t),
            (None, None) => Input::Up,
        }
    }

    fn spawn(&mut self) -> Result<(), String> {
        // pi takes a missing file's path as the prompt text and reads an
        // empty one as no prompt, so a pi never starts without the rules.
        let system = self.spec.state.join("system.md");
        if std::fs::read_to_string(&system).ok().as_deref() != Some(SYSTEM) {
            write_system(&self.spec.state)?;
        }
        if let Some(shell) = self
            .spec
            .shell
            .as_ref()
            .filter(|_| self.spec.agent.is_none())
        {
            shell.install()?;
        }
        let commit = std::fs::read_to_string(self.spec.skills.join("COMMIT"))
            .ok()
            .and_then(|t| shift::skills_commit(&t));
        let repos = std::fs::read_to_string(self.spec.skills.join(settings::SKILL_REPOS_FILE))
            .map(|t| shift::skill_repos(&t))
            .unwrap_or_default();
        let mark = leftovers::mark(&self.spec.factory);
        let [millwright, factory] = &self.spec.logins;
        self.named = !millwright.is_empty();
        let mut env: Vec<(String, String)> = self
            .kept_env
            .0
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        env.extend(self.spec.env.iter().cloned());
        env.extend(app_logins(millwright, factory));
        env.extend(
            commit
                .iter()
                .map(|c| ("MW_SKILLS_COMMIT".to_owned(), c.clone())),
        );
        env.push((leftovers::MARK_ENV.to_owned(), mark.clone()));
        let (stdin, stdout): (
            Box<dyn AsyncWrite + Send + Unpin>,
            Box<dyn tokio::io::AsyncRead + Send + Unpin>,
        ) = match &self.spec.agent {
            Some(agent) => {
                let (read, write) = agent_stream(agent, &env)?;
                self.agent_up = true;
                (Box::new(write), Box::new(read))
            }
            None => {
                let mut command = Command::from(bounded::program(&self.spec.program));
                command
                    .args(&self.spec.args)
                    .env_clear()
                    .envs(env.iter().map(|(k, v)| (k, v)))
                    .env("TMPDIR", scratch::dir(&self.spec.state, &self.spec.factory))
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::inherit())
                    .kill_on_drop(true);
                let mut child = command
                    .spawn()
                    .map_err(|e| format!("{}: {e}", self.spec.program.display()))?;
                let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                    return Err("pi's stdin or stdout was not piped".into());
                };
                self.child = Some(child);
                (Box::new(stdin), Box::new(stdout))
            }
        };
        self.generation += 1;
        let generation = self.generation;
        // What pi left running is the agent's to end, as its own user.
        self.mark = self.spec.agent.is_none().then_some(mark);
        self.run_since = None;
        self.calls.clear();
        let tx = self.pi_tx.clone();
        self.reader = Some(tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                if tx.send((generation, Some(l))).is_err() {
                    return;
                }
            }
            let _ = tx.send((generation, None));
        }));
        self.stdin = Some(stdin);
        self.turn = Turn::default();
        self.shift_id = self
            .store
            .open_shift(&self.spec.factory, now(), commit.as_deref(), &repos)
            .inspect_err(|e| eprintln!("industry-workshop: {}: {e}", self.spec.factory))
            .ok();
        self.skills_commit = commit;
        self.skill_repos = repos;
        self.first_out = None;
        self.steers.clear();
        self.queue.clear();
        self.heard = false;
        Ok(())
    }

    /// Hands `first` to the pacer and carries out what it asks, and what
    /// carrying that out gives in turn.
    async fn feed(&mut self, first: Input) {
        self.feed_all(vec![first]).await;
    }

    /// As `feed`, for several inputs in order. What carrying one out gives
    /// comes after all of them.
    async fn feed_all(&mut self, first: Vec<Input>) {
        let mut inputs = VecDeque::from(first);
        while let Some(i) = inputs.pop_front() {
            if i == Input::TurnEnd {
                self.run_since = None;
            }
            // The run read what it was prompted with; only a steer can be
            // waiting for the next one.
            if i == Input::TurnEnd && !self.handing_over {
                self.heard = false;
                let held = self.held_steers();
                let owed = self.pacer.unanswered();
                self.unsettled
                    .retain(|m| held.contains(m) || owed.contains(m));
                let unsettled = &self.unsettled;
                self.stopped_on.retain(|m| unsettled.contains(m));
                self.steers.retain(|(m, _)| held.contains(m));
                if !self.turn_refused {
                    self.waited = None;
                }
            }
            let actions = self.pacer.on(i);
            // A refused prompt settles, but no pass ran.
            if self.pacer.take_pass_end() && !self.turn_refused {
                let at = now();
                self.beat.pass = Some(at);
                if let Some(tx) = &self.spec.passed {
                    // The record is kept elsewhere; a gone keeper of it
                    // stops no pass.
                    let _ = tx.send(Passed {
                        factory: self.spec.factory.clone(),
                        at,
                        shift: self.pacer.shift_now(),
                        holds: self.guard_holds(at),
                    });
                }
            }
            for action in actions {
                match action {
                    Action::Send(m) => self.send(&m).await,
                    Action::Handover(p) => {
                        self.handing_over = true;
                        self.handover = None;
                        self.send(&ToPi::Prompt(p)).await;
                    }
                    Action::EndShift(end) => inputs.extend(self.end_shift(end).await),
                    Action::Note(text) => self.note(&text),
                    Action::Restart => {
                        let next = self.spawn_input(true);
                        inputs.push_back(next);
                    }
                    Action::GiveUp(why) => {
                        self.stop().await;
                        self.note(&format!(
                            "Millwright stopped: {why}. A person needs to look at it and restart industry-workshop."
                        ));
                    }
                }
            }
        }
    }

    /// Stops the outgoing pi and starts the next one. Says what the pacer
    /// should hear of it. A handover that failed is a note and less to go on,
    /// never a stopped chat.
    async fn end_shift(&mut self, end: ShiftEnd) -> Vec<Input> {
        self.handing_over = false;
        // Nothing settled during the hold, so any of these may be unread or
        // read in the turn that showed nothing. The new agent gets them all,
        // and not also in the last lines. A planned stop is no stop on them.
        let mut inputs: Vec<Input> = self.unsettled.iter().cloned().map(Input::Admin).collect();
        // Read before the stop: its wait can take seconds, and a message
        // typed in it arrives as an input of its own, so it must not also be
        // in these lines.
        let summary = self.summary();
        self.stop().await;
        // The next agent starts from the handover, not from the files.
        let scratch_bytes = self.empty_scratch("at the shift's end");
        // A turn the hold cut short may still have said something. A reply
        // that settled is worth more than one that did not.
        let mut said = self.handover.take();
        if said.as_deref().is_none_or(rpc::is_quiet) {
            said = self.turn.reply().map(str::to_string).or(said);
        }
        // Before the cut, which could leave half a secret that no match finds.
        let said = said.map(|t| self.spec.scrub.clean(&t));
        let kept = said
            .as_deref()
            .filter(|t| !rpc::is_quiet(t))
            .map(shift::cut);
        self.keep_record(&end, kept);
        if let Some(id) = self.shift_id.take()
            && let Err(e) = self.store.close_shift(id, &end, now())
        {
            eprintln!("industry-workshop: {}: {e}", self.spec.factory);
        }
        self.record(&serde_json::json!({
            "industry-workshop": "shift ended",
            "why": end.why.as_str(),
            "scratch_bytes": scratch_bytes,
        }));
        self.first_refused = false;
        self.first = Some(match (&said, kept) {
            (None, _) => self.first_prompt.to_string(),
            (Some(_), body) => format!(
                "{}\n\n{}",
                self.first_prompt,
                body.unwrap_or(NOTHING_TO_HAND_OVER)
            ),
        });
        let next = self.spawn_with(summary, false);
        // After the last lines were read: the note is not news to pi.
        if said.is_none() {
            self.note(NO_HANDOVER);
        }
        match next {
            // As after an exit: the pacer hears the messages once the next
            // start is decided, so they are kept for that pi.
            Input::Down(_) => inputs.insert(0, next),
            // While the pacer counts pi as down, so they join the first prompt.
            _ => inputs.push(next),
        }
        inputs
    }

    /// Empties pi's scratch, which no pi may be using, and says how much it
    /// held. What it cannot remove is logged and left: the next empty tries
    /// again, and the disk guard watches the disk.
    fn empty_scratch(&self, when: &str) -> u64 {
        if self.spec.agent.is_some() {
            return 0;
        }
        let dir = scratch::dir(&self.spec.state, &self.spec.factory);
        match scratch::empty(&dir) {
            Ok(0) => 0,
            Ok(n) => {
                eprintln!(
                    "industry-workshop: {}: removed {} of scratch {when}",
                    self.spec.factory,
                    scratch::human(n)
                );
                n
            }
            Err(e) => {
                eprintln!(
                    "industry-workshop: {}: {}: {e}",
                    self.spec.factory,
                    dir.display()
                );
                0
            }
        }
    }

    /// For watching which skills get used, so a failure changes nothing else.
    fn count_skill_read(&self, raw: &str) {
        let (Some(id), Some(path)) = (self.shift_id, rpc::skill_read(raw, &self.spec.skills))
        else {
            return;
        };
        if let Err(e) = self.store.add_skill_read(id, &path) {
            eprintln!("industry-workshop: {}: {e}", self.spec.factory);
        }
    }

    /// Counts a command the merge guard held, for the line's record. For
    /// watching only, so a failure changes nothing else.
    fn count_guard_hold(&self, raw: &str) {
        if !rpc::guard_hold(raw) {
            return;
        }
        let Some(day) = day(now()) else {
            return;
        };
        if let Err(e) = self.store.add_guard_hold(&self.spec.factory, &day) {
            eprintln!("industry-workshop: {}: {e}", self.spec.factory);
        }
    }

    /// The merge guard's holds on the day of `at`, as the store counted them.
    fn guard_holds(&self, at: i64) -> Option<queue::line::Holds> {
        let day = day(at)?;
        match self.store.guard_holds(&self.spec.factory, &day) {
            Ok(count) => Some(queue::line::Holds { day, count }),
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
                None
            }
        }
    }

    /// The size of the tool result this record ends, with the head of the
    /// call it ends. For the shift record only, so a call never seen starting
    /// still counts, with no head.
    fn tool_size(&mut self, raw: &str) -> Option<ToolSize> {
        if let Some((id, head)) = rpc::tool_call(raw) {
            self.calls.insert(id, head);
            return None;
        }
        let (id, tool, bytes) = rpc::tool_result(raw)?;
        let head = self.calls.remove(&id).unwrap_or_default();
        Some(ToolSize { tool, head, bytes })
    }

    /// Appends to `<state>/shifts/<factory>.jsonl`. It is for watching growth
    /// over weeks, so a failure changes nothing else.
    fn keep_record(&self, end: &ShiftEnd, handover: Option<&str>) {
        let dir = self.spec.state.join("shifts");
        let written = std::fs::create_dir_all(&dir).and_then(|()| {
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(dir.join(format!("{}.jsonl", self.spec.factory)))?;
            let record = shift::record(
                end,
                now(),
                handover,
                self.skills_commit.as_deref(),
                &self.skill_repos,
            );
            writeln!(f, "{}", self.spec.scrub.clean(&record))
        });
        if let Err(e) = written {
            eprintln!(
                "industry-workshop: {}: shift record: {e}",
                self.spec.factory
            );
        }
    }

    /// The steers pi may still hold: those it has not answered yet, and
    /// those its queue lists. pi lists a steer as it expands it, so when
    /// the queue holds one no steer's text matches, every answered steer is
    /// taken as held.
    fn held_steers(&self) -> Vec<String> {
        let listed = self
            .steers
            .iter()
            .filter(|(m, answered)| *answered && self.queue.contains(m))
            .count();
        let unknown = self.queue.len() > listed;
        self.steers
            .iter()
            .filter(|(m, answered)| !answered || unknown || self.queue.contains(m))
            .map(|(m, _)| m.clone())
            .collect()
    }

    async fn send(&mut self, m: &ToPi) {
        let Some(stdin) = self.stdin.as_mut() else {
            return;
        };
        match m {
            ToPi::Steer(text) => self.steers.push((text.clone(), false)),
            ToPi::Prompt(text) if self.first.as_ref().is_some_and(|f| text.starts_with(f)) => {
                self.first_out = Some(text.clone());
            }
            ToPi::Prompt(_) => {}
        }
        if matches!(m, ToPi::Prompt(_)) && !self.handing_over {
            self.run_since = Some(now());
            self.run_ended = false;
        }
        let mut wire = m.wire();
        wire.push('\n');
        // A pi that stopped reading also closes its stdout; that brings the
        // restart, and an administrator's message not yet settled is sent
        // to the next pi. The pacer cannot keep it: it was already handed
        // over.
        if let Err(e) = stdin.write_all(wire.as_bytes()).await {
            self.record(&serde_json::json!({ "industry-workshop": "write to pi failed", "error": e.to_string() }));
        }
    }

    async fn on_pi(&mut self, record: Option<String>) {
        let Some(raw) = record else {
            // A message typed in a hold never reached this pi.
            let read = std::mem::take(&mut self.heard) && !self.handing_over;
            self.handing_over = false;
            self.handover = None;
            let status = self.reap().await;
            self.record(&serde_json::json!({
                "industry-workshop": "pi exited",
                "status": status.map(|s| s.to_string()),
            }));
            // What the turn had so far is in the transcript; half a reply is
            // not shown.
            self.turn = Turn::default();
            let mut inputs = vec![Input::Down(now())];
            let mut kept = Vec::new();
            // Taken apart from what this stop adds: two messages with the
            // same words are one stop each, and each is sent again.
            let mut stopped_before = if read {
                std::mem::take(&mut self.stopped_on)
            } else {
                Vec::new()
            };
            for m in std::mem::take(&mut self.unsettled) {
                if let Some(at) = stopped_before.iter().position(|r| *r == m) {
                    stopped_before.remove(at);
                    self.note(&format!(
                        "{NOT_SENT_AGAIN} \"{}\", so it was not sent again.",
                        short(&m)
                    ));
                    self.dropped.push(m);
                    continue;
                }
                if read {
                    self.stopped_on.push(m.clone());
                }
                // After the stop, so the pacer keeps them for the next pi,
                // which hears them after where it left off.
                inputs.push(Input::Admin(m.clone()));
                kept.push(m);
            }
            self.unsettled = kept;
            self.feed_all(inputs).await;
            return;
        };
        self.raw(&raw);
        if let Some(why) = agent_told(&raw) {
            // Each start says it again: the chat shows it once.
            if self.agent_told.as_ref() != Some(&why) {
                self.note(&why);
                self.agent_told = Some(why);
            }
            return;
        }
        self.count_skill_read(&raw);
        self.count_guard_hold(&raw);
        if let Some(t) = self.tool_size(&raw) {
            self.feed(Input::Tool(t)).await;
        }
        let answer = rpc::response(&raw);
        if answer.is_some_and(|a| a.took()) {
            self.heard = true;
        }
        if answer.is_some_and(|a| a.refused()) {
            if self.first_back().await {
                return;
            }
            if !self.handing_over {
                self.note(REFUSED);
            }
            self.answer_senders(NOT_READ);
            self.turn_refused = true;
            self.feed(Input::TurnEnd).await;
            self.turn_refused = false;
            return;
        }
        if answer.is_some_and(|a| a.answers_steer()) {
            // pi answers steers in the order they came.
            let at = self.steers.iter().position(|(_, answered)| !answered);
            if answer.is_some_and(|a| a.steer_refused()) {
                // pi did not queue it, so no run will read it, and it is
                // not sent again: the administrator is asked to.
                if let Some(at) = at {
                    let (m, _) = self.steers.remove(at);
                    if let Some(u) = self.unsettled.iter().position(|u| *u == m) {
                        self.unsettled.remove(u);
                    }
                    if !self.unsettled.contains(&m) {
                        self.stopped_on.retain(|r| *r != m);
                    }
                }
                self.note(REFUSED);
            } else if let Some(at) = at {
                self.steers[at].1 = true;
            }
            if !self.queue.is_empty() {
                self.feed(Input::Stranded).await;
            }
            return;
        }
        if answer.is_some_and(|a| a.handled_prompt()) {
            if self.first_back().await {
                return;
            }
            // No run started, so no settle will come.
            self.answer_senders(NOT_READ);
            self.feed(Input::TurnEnd).await;
            return;
        }
        match rpc::parse(&raw) {
            FromPi::TurnEnd => {
                let turn = std::mem::take(&mut self.turn);
                let mut inputs = Vec::new();
                if self.handing_over {
                    // A later run answers a subagent's report, not this
                    // prompt, so its `NOTHING_NEW` says nothing of the handover.
                    if let Some(reply) = turn.reply()
                        && (self.handover.is_none() || !rpc::is_quiet(reply))
                    {
                        self.handover = Some(reply.to_string());
                    }
                } else {
                    // Before the pacer hears the settle, which may send the
                    // next senders' messages.
                    self.answer_senders(turn.reply().filter(|r| !rpc::is_quiet(r)).unwrap_or(""));
                    for l in turn.lines(now()) {
                        self.append(&l);
                    }
                    // The first prompt may invite `NOTHING_NEW`, so a message
                    // in it can settle with no answer. It is asked about
                    // once more, as any turn would answer it. The pacer hears
                    // this before the settle, so nothing that waited goes
                    // first and the settle leaves the message unsettled.
                    let first = self.first_out.take().is_some();
                    if first {
                        self.first = None;
                    }
                    if first && turn.reply().is_none_or(rpc::is_quiet) {
                        let steers = &self.steers;
                        let unanswered: Vec<String> = self
                            .unsettled
                            .iter()
                            .filter(|m| !steers.iter().any(|(s, _)| s == *m))
                            .cloned()
                            .collect();
                        if !unanswered.is_empty() {
                            inputs.push(Input::Unanswered(unanswered));
                        }
                    }
                }
                inputs.push(Input::TurnEnd);
                if !self.queue.is_empty() {
                    inputs.push(Input::Stranded);
                }
                self.feed_all(inputs).await;
            }
            FromPi::Jobs(n) => self.feed(Input::Jobs(n)).await,
            FromPi::Context(n) => self.feed(Input::Context(n)).await,
            FromPi::Steering(queue) => {
                self.queue = queue;
                // A pacer that is idle has seen the settle, so no run will
                // read what pi holds; one that is not leaves it to the run.
                if !self.queue.is_empty() {
                    self.feed(Input::Stranded).await;
                }
            }
            e => self.turn.push(e),
        }
    }

    /// When no run started for the first prompt, gives it back to the pacer,
    /// messages and all: nothing in it was read, so nothing in it settles.
    /// Says whether it did.
    async fn first_back(&mut self) -> bool {
        let Some(prompt) = self.first_out.take() else {
            return false;
        };
        self.heard = false;
        if !std::mem::replace(&mut self.first_refused, true) {
            self.note(FIRST_REFUSED);
        }
        self.feed(Input::Refused(prompt)).await;
        true
    }

    async fn reap(&mut self) -> Option<ExitStatus> {
        self.stdin = None;
        if std::mem::take(&mut self.agent_up) {
            // Its output ended: the stream is closed whole, and the agent
            // ends what is left.
            self.close_reader();
            self.end_leftovers();
            return None;
        }
        let mut child = self.child.take()?;
        // Its stdout closed, so it is stopping or stopped; a pi that closed
        // its stdout and kept running would hold its slot for nothing.
        let _ = child.start_kill();
        let status = child.wait().await.ok();
        self.end_leftovers();
        status
    }

    /// Ends the task that reads pi's output, which closes the agent's
    /// stream where it held its reading half.
    fn close_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
    }

    /// Kills what the pi that just stopped left running, and says so in the
    /// transcript. The next pi starts clean, and a command that never
    /// returned holds nothing.
    fn end_leftovers(&mut self) {
        self.run_since = None;
        let Some(mark) = self.mark.take() else { return };
        let n = leftovers::kill(&mark);
        if n > 0 {
            self.record(&serde_json::json!({
                "industry-workshop": "killed what pi left running",
                "processes": n,
            }));
        }
    }

    /// Ends the run going now when it was prompted more than
    /// `MW_PASS_MAX_AGE` before `at`: pi aborts it, which kills the tool call
    /// it waits on, and settles. Once a run; the liveness check reports a pi
    /// that does not settle even then.
    async fn end_old_run(&mut self, at: i64) {
        let (Some(max), Some(since)) = (self.spec.pass_max_age, self.run_since) else {
            return;
        };
        if self.run_ended || at.saturating_sub(since) <= i64::from(max) {
            return;
        }
        self.run_ended = true;
        self.record(&serde_json::json!({
            "industry-workshop": "run ended for its age",
            "seconds": at.saturating_sub(since),
        }));
        self.note(&format!(
            "Millwright's run went on longer than MW_PASS_MAX_AGE, {max} seconds, and was ended so the next pass can start."
        ));
        let Some(stdin) = self.stdin.as_mut() else {
            return;
        };
        if let Err(e) = stdin.write_all(ABORT.as_bytes()).await {
            self.record(&serde_json::json!({ "industry-workshop": "write to pi failed", "error": e.to_string() }));
        }
    }

    /// Stops pi in order: closing its stdin lets its shutdown hooks run, and
    /// those stop any subagents. A kill would leave them behind. What pi
    /// still writes reaches the transcript and the turn, and nothing else.
    async fn stop(&mut self) {
        self.stdin = None;
        let child = self.child.take();
        let agent = std::mem::take(&mut self.agent_up);
        if child.is_some() || agent {
            let by = Instant::now() + Duration::from_secs(shift::STOP_GRACE_SECONDS);
            while let Ok(Some((generation, record))) = timeout_at(by, self.pi_rx.recv()).await {
                if generation != self.generation {
                    continue;
                }
                let Some(raw) = record else { break };
                self.raw(&raw);
                self.count_skill_read(&raw);
                self.count_guard_hold(&raw);
                self.turn.push(rpc::parse(&raw));
            }
            if let Some(mut child) = child
                && timeout_at(by, child.wait()).await.is_err()
            {
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
            if agent {
                // The stream closes whole: the agent hears it and ends pi.
                self.close_reader();
            }
        }
        self.end_leftovers();
        // Anything later from the old process is not read.
        self.generation += 1;
    }

    /// The factory's last lines as plain text, for a new pi. The stored
    /// lines of messages unsettled or dropped are left out, the newest of
    /// each text, so a message reaches a new pi once at most.
    fn summary(&mut self) -> Option<String> {
        let lines = match self.store.recent(&self.spec.factory, RECENT) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
                return None;
            }
        };
        let left: Vec<Line> = match self.store.unanswered(&self.spec.factory, RECENT) {
            Ok(l) => l
                .into_iter()
                .filter(|(l, marked)| is_told(l.at, *marked))
                .map(|(l, _)| l)
                .collect(),
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
                Vec::new()
            }
        };
        // Newest first: a message waiting is the latest line of its text,
        // and an older one with the same text was answered.
        let mut unsettled = self.unsettled.clone();
        let mut dropped = std::mem::take(&mut self.dropped);
        let mut kept = Vec::new();
        for l in lines.into_iter().rev() {
            if l.kind == Kind::Admin {
                if let Some(at) = unsettled.iter().position(|m| *m == l.text) {
                    unsettled.remove(at);
                    continue;
                }
                if let Some(at) = dropped.iter().position(|m| *m == l.text) {
                    // Still among the recent lines, so still left out.
                    self.dropped.push(dropped.remove(at));
                    continue;
                }
            }
            if l.kind == Kind::Note && l.text.starts_with(NOT_SENT_AGAIN) {
                continue;
            }
            kept.push(l);
        }
        kept.reverse();
        resume(&kept, &left)
    }

    /// Answers the senders' messages of the turn that ended with `reply`,
    /// cleaned and masked as every line is: the answer leaves for a program
    /// outside.
    fn answer_senders(&mut self, reply: &str) {
        let ids = self.pacer.take_asked();
        if ids.is_empty() {
            return;
        }
        let reply = self.spec.scrub.clean_and_mask(reply);
        for id in ids {
            if let Err(e) = self.store.set_answer(&self.spec.factory, id, &reply) {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
            }
        }
    }

    fn note(&self, text: &str) {
        self.append(&Line {
            kind: Kind::Note,
            text: text.to_string(),
            links: Vec::new(),
            at: now(),
            from: None,
        });
    }

    /// Keeps `line` with known secrets taken out and what looks secret
    /// hidden: people read it on the page.
    fn append(&self, line: &Line) {
        let line = Line {
            text: self.spec.scrub.clean_and_mask(&line.text),
            ..line.clone()
        };
        self.tell_waits(&line);
        match self.store.append(&self.spec.factory, &line) {
            Ok(seq) => {
                // No page listening is not an error.
                let _ = self.notify.send((self.spec.factory.clone(), seq));
            }
            Err(e) => eprintln!("industry-workshop: {}: {e}", self.spec.factory),
        }
    }

    /// What `line` says waits on the administrator, taken to the store.
    ///
    /// The report is read here because this is where the model's own reply is
    /// written, and the store is the one thing this keeper and the page's
    /// server share. A line that names no waits changes nothing: ordinary
    /// talk does not clear a deck an earlier report raised. A row a report
    /// names again is held by that report's time, so an answer the millwright
    /// has not settled comes back rather than disappearing; a report whose
    /// deck cannot be read is dropped, and its rows come back with the next
    /// report.
    fn tell_waits(&self, line: &Line) {
        if !matches!(line.kind, Kind::Millwright | Kind::Question) {
            return;
        }
        let rows = crate::ask::waits_of(&line.text, line.at);
        if rows.is_empty() {
            return;
        }
        // A deck that cannot be read is left as it is: a report's rows can
        // come back with the next report, an overwritten deck cannot.
        let mut held = match self.store.waits(&self.spec.factory) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", self.spec.factory);
                return;
            }
        };
        held.record(rows);
        if let Err(e) = self.store.set_waits(&self.spec.factory, &held) {
            eprintln!("industry-workshop: {}: {e}", self.spec.factory);
        }
    }

    /// One of industry-workshop's own records in the transcript, beside pi's.
    fn record(&mut self, v: &Value) {
        self.raw(&v.to_string());
    }

    /// pi's records as they stream are not written down: while one streams,
    /// a secret can stand cut short, which no match can find.
    fn raw(&mut self, line: &str) {
        if rpc::streaming(line) {
            return;
        }
        let line = self.spec.scrub.clean(line);
        let Some(f) = self.transcript.as_mut() else {
            return;
        };
        if let Err(e) = writeln!(f, "{line}") {
            eprintln!("industry-workshop: {}: transcript: {e}", self.spec.factory);
        }
    }
}

/// Writes `<state>/system.md` whole: into a file of its own, then moved
/// over the old one. Sessions share the file, and a pi starting while
/// another session writes it must read the whole prompt, not half of it.
/// The agent's stream: connected, given the one line, and split into the
/// half pi's output is read from and the half its input is written to.
/// Dropping the writing half ends pi's input, as closing its stdin does.
fn agent_stream(
    agent: &AgentLaunch,
    env: &[(String, String)],
) -> Result<
    (
        tokio::net::unix::OwnedReadHalf,
        tokio::net::unix::OwnedWriteHalf,
    ),
    String,
> {
    let at = agent.socket.display();
    let mut stream = std::os::unix::net::UnixStream::connect(&agent.socket)
        .map_err(|e| format!("the agent's socket {at}: {e}"))?;
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .and_then(|()| stream.write_all(agent_line(&agent.model, env).as_bytes()))
        .and_then(|()| stream.set_nonblocking(true))
        .map_err(|e| format!("the agent's socket {at}: {e}"))?;
    let stream = tokio::net::UnixStream::from_std(stream)
        .map_err(|e| format!("the agent's socket {at}: {e}"))?;
    Ok(stream.into_split())
}

fn write_system(state: &Path) -> Result<(), String> {
    let path = state.join("system.md");
    settings::write_atomic(&path, SYSTEM.as_bytes(), 0o644)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The start of a message, to name it in a note.
fn short(m: &str) -> String {
    const MAX: usize = 60;
    let first = m.lines().next().unwrap_or("");
    if first.chars().count() > MAX || first.len() < m.len() {
        let cut: String = first.chars().take(MAX).collect();
        format!("{}...", cut.trim_end())
    } else {
        first.to_string()
    }
}

/// What a new pi is told of `lines`, the factory's last lines oldest first,
/// or `None` when they hold nothing but what it was reading. Each line is
/// cut to `RESUME_LINE_MAX` and the whole kept within `RESUME_MAX`, newest
/// first: the administrator's and the senders' lines before the others, so
/// long pass reports cannot push out what a person or a program asked. A
/// sender's line that is in `left` had no answer, and says so.
pub fn resume(lines: &[Line], left: &[Line]) -> Option<String> {
    if !lines.iter().any(|l| l.kind != Kind::Working) {
        return None;
    }
    let entries: Vec<(bool, String)> = lines
        .iter()
        .filter_map(|l| {
            let mut e = entry(l)?;
            if l.kind == Kind::Sender && left.contains(l) {
                e.push_str(&format!("\n{LEFT_UNANSWERED}"));
            }
            Some((matches!(l.kind, Kind::Admin | Kind::Sender), e))
        })
        .collect();
    let mut keep = vec![false; entries.len()];
    let mut total = 0;
    for first in [true, false] {
        for (at, (_, e)) in entries
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, (p, _))| *p == first)
        {
            if total + e.chars().count() > RESUME_MAX {
                // An older line of the same rank is not kept over a newer.
                break;
            }
            total += e.chars().count();
            keep[at] = true;
        }
    }
    let mut s = String::from(RESUME_HEAD);
    let left_out = keep.iter().filter(|k| !**k).count();
    if left_out > 0 {
        s.push_str(&format!(
            "{left_out} of them are left out for length: older ones, and the millwright's and the factory's before the administrator's and the senders'.\n"
        ));
    }
    for ((_, e), k) in entries.iter().zip(keep) {
        if k {
            s.push_str(e);
        }
    }
    Some(s)
}

/// Whether a message posted at `said` is recent enough at the start at
/// `started` for the chat and the session to be told that it had no answer.
fn is_told(said: i64, started: i64) -> bool {
    started.saturating_sub(said) <= LEFT_TOLD
}

/// The chat's line, at the start at `started`, on the messages of `left`
/// that are told of ([`is_told`]): the newest [`LEFT_NAMED`] by number and
/// sender. `None` with none of them.
fn left_note(left: &[Left], started: i64) -> Option<Line> {
    let told: Vec<&Left> = left.iter().filter(|l| is_told(l.at, started)).collect();
    if told.is_empty() {
        return None;
    }
    let named: Vec<String> = told
        .iter()
        .rev()
        .take(LEFT_NAMED)
        .map(|l| format!("{} from {}", l.id, l.sender))
        .collect();
    let more = match told.len() - named.len() {
        0 => String::new(),
        n => format!(" and {n} older"),
    };
    let (what, them) = if told.len() == 1 {
        ("this message was", "it")
    } else {
        ("these messages were", "them")
    };
    Some(Line {
        kind: Kind::Note,
        text: format!(
            "The workshop started again before {what} answered: {}{more}. \
             Millwright does not take {them} up again by itself.",
            named.join(", ")
        ),
        links: Vec::new(),
        at: started,
        from: None,
    })
}

/// One line as a new pi reads it, from its LF on, or `None` for one it need
/// not read.
fn entry(l: &Line) -> Option<String> {
    let (text, cut) = match l.text.char_indices().nth(RESUME_LINE_MAX) {
        Some((at, _)) => (&l.text[..at], true),
        None => (l.text.as_str(), false),
    };
    let who = match l.kind {
        Kind::Millwright | Kind::Question => "You",
        Kind::Admin => "Administrator",
        Kind::Factory | Kind::Folded => "Factory",
        Kind::Note => "Note",
        // A new agent must not take an old sender's words for the
        // administrator's either, so every line of them stays quoted under
        // the sender's label. The cut marker is industry's, so outside it.
        Kind::Sender => {
            let mut e = format!(
                "\nSender {}, a program and not the administrator, wrote:\n{}",
                l.from.as_deref().unwrap_or("unnamed"),
                crate::pacer::quote_sender(text)
            );
            if cut {
                e.push_str(&format!("\n{RESUME_CUT}"));
            }
            return Some(e);
        }
        // What it was reading says nothing it needs.
        Kind::Working => return None,
    };
    Some(if cut {
        format!("\n{who}: {text} {RESUME_CUT}")
    } else {
        format!("\n{who}: {text}")
    })
}
