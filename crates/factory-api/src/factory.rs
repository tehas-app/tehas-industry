//! One way to reach a factory: a [`Factory`] handle over a [`Backend`], with
//! a named method for each command industry runs, so a caller names what it
//! asks and never how tehas spells it. The arguments after `tehas` are built
//! in factory-api: here, and by the builders in lib.rs and below. Those for
//! a limit and a host message are internal since 2.0; the rest stay public
//! for a caller that runs a command some other way (a host step, a shell
//! line over ssh).

use std::future::Future;
use std::io;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use crate::session::{
    self, SessionCheck, SessionEnded, SessionFailure, SessionSaved, SessionStarted,
};
use crate::{
    Api, ChatHost, Drain, History, HistoryLines, HostMessageSet, LimitSet, LimitShow, OrderSet,
    Status,
};

/// How long `tehas refresh --pr N` may take ([`Backend::refresh`]). Its
/// own calls to GitHub wait up to 20 s, and the exec into the machine comes
/// on top. A backend runs the ask with it, and the loop bounds a flight of
/// asks by it.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(30);

/// What a command gave back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// The exit status; None when a signal ended it.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    /// The first line of standard error, for the log. Of a factory's `tehas`
    /// a backend passes over the notices before it, and may put the last line
    /// behind it, on the same line.
    pub stderr: String,
    /// Bytes seen on the error end, counted before the cut to its first
    /// line: at most one byte past the cap of a capped ask. Zero when the
    /// way of running kept no error stream to count.
    pub stderr_bytes: usize,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.status == Some(0)
    }

    /// The command worked and its answer, printed, is no or not yet: exit 3
    /// in tehas 1.x (its contract's "Exit statuses"). `tehas status --json`
    /// says so when it is stale or `fail`, and `tehas drain` while cycles
    /// still run. 1 is a command that failed.
    pub fn not_yet(&self) -> bool {
        self.status == Some(3)
    }

    /// Exit 0, or [`Output::not_yet`]: the answer is printed.
    pub fn answered(&self) -> bool {
        self.ok() || self.not_yet()
    }

    /// `tehas status --json` prints its object and exits [`Output::not_yet`]
    /// when the status is stale or the state is `fail`: the command ran, the
    /// answer is "not yet". Any other exit prints no object.
    pub fn status(&self) -> Result<Status, String> {
        if !self.answered() {
            return Err(self.failure());
        }
        let text = std::str::from_utf8(&self.stdout).map_err(|_| "not UTF-8".to_owned())?;
        match Status::parse(text) {
            Ok(status) => Ok(status),
            // A "not yet" with no object is a plain refusal; its message helps more.
            Err(_) if self.not_yet() => Err(self.failure()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Why it did not succeed, in a few words for the log. What the command
    /// wrote is named as its own and stands in quotes ([`bounded::quoted`]).
    pub fn failure(&self) -> String {
        let status = match self.status {
            Some(s) => format!("exit {s}"),
            None => "ended by a signal".to_owned(),
        };
        if self.stderr.is_empty() {
            status
        } else {
            format!("{status}: it said {}", bounded::quoted(&self.stderr))
        }
    }
}

/// How a command reaches the factory's machine and runs as its user
/// (tehas's `docs/specs/2026-10-17-factories.md`, "Backends", `run`).
pub trait Backend {
    /// Run `tehas <args>` as the factory's user on its machine.
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send;

    /// Run `tehas <args>` as the factory's user with `input` on its
    /// standard input, for an answer in words (`tehas answer --text -`). A
    /// backend that cannot says so, and nothing runs.
    fn run_input(
        &self,
        factory: &str,
        args: &[String],
        input: &[u8],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        let _ = (factory, args, input);
        async {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this backend sends no standard input",
            ))
        }
    }

    /// Run `tehas refresh --pr <pr> --json` as the factory's user: ask it to
    /// refresh one pull request (`control::refresh`), bounded by
    /// [`REFRESH_TIMEOUT`]. A backend that cannot says so, and the ask is
    /// made again next turn.
    fn refresh(&self, factory: &str, pr: u64) -> impl Future<Output = io::Result<Output>> + Send {
        let _ = (factory, pr);
        async {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this backend runs no tehas refresh",
            ))
        }
    }

    /// Run `tehas start <issue> --json` as the factory's user: approve the
    /// issue from the host, for the factory's next poll (feature
    /// `host-start`). A backend that cannot says so, and nothing starts.
    fn start(&self, factory: &str, issue: u64) -> impl Future<Output = io::Result<Output>> + Send {
        let _ = (factory, issue);
        async {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "this backend runs no tehas start",
            ))
        }
    }

    /// Run `tehas disk [--full] --json` as the factory's user. A backend
    /// with no bound of its own for the walk runs it as any other command.
    fn disk(&self, factory: &str, full: bool) -> impl Future<Output = io::Result<Output>> + Send
    where
        Self: Sync,
    {
        let args = crate::disk::disk_args(full);
        async move { self.run(factory, &args).await }
    }
}

/// One factory, reached through `backend`.
pub struct Factory<'a, B> {
    backend: &'a B,
    name: &'a str,
}

// By hand: a derive would ask `B: Clone`, and the handle holds only references.
impl<B> Clone for Factory<'_, B> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<B> Copy for Factory<'_, B> {}

impl<'a, B: Backend> Factory<'a, B> {
    pub fn new(backend: &'a B, name: &'a str) -> Self {
        Factory { backend, name }
    }

    /// `tehas api --json`: the release and the features.
    pub async fn api(&self) -> io::Result<Output> {
        self.backend.run(self.name, &api_args()).await
    }

    /// `tehas status --json`.
    pub async fn status(&self) -> io::Result<Output> {
        self.backend.run(self.name, &status_args()).await
    }

    /// `tehas status`, the text a person reads.
    pub async fn status_text(&self) -> io::Result<Output> {
        self.backend.run(self.name, &status_text_args()).await
    }

    /// `tehas limit --json`.
    pub async fn limit(&self) -> io::Result<Output> {
        self.backend.run(self.name, &limit_args()).await
    }

    /// `tehas limit set`. None, and nothing run, when tehas would refuse
    /// the limit.
    pub fn limit_set(&self, limit: &LimitSet) -> Option<Asked<'a, B>> {
        Some(self.ask(limit.args()?))
    }

    /// `tehas limit clear`.
    pub async fn limit_clear(&self) -> io::Result<Output> {
        self.backend.run(self.name, &limit_clear_args()).await
    }

    /// `tehas drain --json`: place the drain and say which cycles still run.
    pub async fn drain(&self) -> io::Result<Output> {
        self.backend.run(self.name, &drain_args()).await
    }

    /// `tehas drain --wait <seconds> --json`: the same, waiting up to
    /// `seconds` for the cycles to end.
    pub async fn drain_wait(&self, seconds: u32) -> io::Result<Output> {
        self.backend.run(self.name, &drain_wait_args(seconds)).await
    }

    /// `tehas limit --json`, read into its type: the limit the factory
    /// holds, or the words that say why it did not answer. Its sibling
    /// [`Factory::limit`] gives the raw output.
    pub async fn limit_read(&self) -> Result<LimitShow, ReadFailure> {
        const LIMIT: &str = "tehas limit";
        let out = self
            .limit()
            .await
            .map_err(|e| ReadFailure::failed(LIMIT, e))?;
        if !out.ok() {
            return Err(ReadFailure::failed(LIMIT, one_line(&out.failure())));
        }
        if out.stdout.len() > LIMIT_ANSWER_MAX {
            return Err(ReadFailure::unreadable(
                LIMIT,
                format!("an answer of more than {LIMIT_ANSWER_MAX} bytes"),
            ));
        }
        LimitShow::parse(&String::from_utf8_lossy(&out.stdout))
            .map_err(|e| ReadFailure::unreadable(LIMIT, one_line(&e.to_string())))
    }

    /// `tehas drain --json`, read into its type: which cycles still run.
    /// Its siblings: [`Factory::drain`] gives the raw output,
    /// [`Factory::drain_wait_read`] waits for the cycles to end.
    pub async fn drain_read(&self) -> Result<Drain, ReadFailure> {
        self.drain_read_args(drain_args()).await
    }

    /// `tehas drain --wait <seconds> --json`, read into its type: which
    /// cycles still run after the wait. An exit 0 and an exit 3 both
    /// answer: the drain is placed, cycles may still run.
    pub async fn drain_wait_read(&self, seconds: u32) -> Result<Drain, ReadFailure> {
        self.drain_read_args(drain_wait_args(seconds)).await
    }

    async fn drain_read_args(&self, args: Vec<String>) -> Result<Drain, ReadFailure> {
        const DRAIN: &str = "tehas drain";
        let out = self
            .backend
            .run(self.name, &args)
            .await
            .map_err(|e| ReadFailure::failed(DRAIN, e))?;
        // Not yet is "cycles still run", with the same answer.
        if !out.answered() {
            return Err(ReadFailure::failed(DRAIN, out.failure()));
        }
        let mut d = Drain::parse(&String::from_utf8_lossy(&out.stdout))
            .map_err(|e| ReadFailure::unreadable(DRAIN, e))?;
        // An answer that speaks against itself is not drained.
        d.drained &= out.ok() && d.running.is_empty();
        Ok(d)
    }

    /// `tehas api --json`, read into its type: the release and the
    /// features, or the words that say why it did not answer. Its sibling
    /// [`Factory::api`] gives the raw output; [`Factory::api_outcome`]
    /// reads what a feature's reader asks of the same command.
    pub async fn api_read(&self) -> Result<Api, ReadFailure> {
        const API: &str = "tehas api";
        let out = self.api().await.map_err(|e| ReadFailure::failed(API, e))?;
        if !out.ok() {
            return Err(ReadFailure::failed(API, out.failure()));
        }
        Api::parse(&String::from_utf8_lossy(&out.stdout))
            .map_err(|e| ReadFailure::unreadable(API, e))
    }

    /// `tehas status --json`, read into its type. An exit 3 that prints
    /// the object is the factory's "not yet", and reads, as
    /// [`Output::status`] reads it.
    pub async fn status_read(&self) -> Result<Status, ReadFailure> {
        const STATUS: &str = "tehas status";
        let out = self
            .status()
            .await
            .map_err(|e| ReadFailure::failed(STATUS, e))?;
        out.status().map_err(|e| ReadFailure::unreadable(STATUS, e))
    }

    /// `tehas status --json`, read into its type whatever the exit says:
    /// tehas prints the object on an exit of 1 as well, and a reader that
    /// reads the answer and ignores the exit (the sweep) takes this. Its
    /// siblings: [`Factory::status_read`] reads an exit that answered,
    /// [`Factory::status`] gives the raw output.
    pub async fn status_read_any(&self) -> Result<Status, ReadFailure> {
        const STATUS: &str = "tehas status";
        let out = self
            .status()
            .await
            .map_err(|e| ReadFailure::failed(STATUS, e))?;
        Status::parse(&String::from_utf8_lossy(&out.stdout))
            .map_err(|e| ReadFailure::unreadable(STATUS, e))
    }

    /// `tehas limit clear`, and the words that say why it did not run or
    /// the factory refused it: the clear prints no answer, so only its
    /// exit says. The read of the limit after a clear stays the caller's:
    /// a clear's exit alone is not the factory's word.
    pub async fn limit_clear_ok(&self) -> Result<(), ReadFailure> {
        let out = self
            .limit_clear()
            .await
            .map_err(|e| ReadFailure::failed("tehas limit", e))?;
        if !out.ok() {
            return Err(ReadFailure::failed("tehas limit clear", out.failure()));
        }
        Ok(())
    }

    /// `tehas wake`: ask the factory for a poll now (feature `wake`). It
    /// returns at once and does not wait for the poll; only its exit says
    /// the poll was asked for.
    pub async fn wake(&self) -> Result<(), ReadFailure> {
        const WAKE: &str = "tehas wake";
        let out = self
            .backend
            .run(self.name, &wake_args())
            .await
            .map_err(|e| ReadFailure::failed(WAKE, e))?;
        if !out.ok() {
            return Err(ReadFailure::failed(WAKE, out.failure()));
        }
        Ok(())
    }

    /// `tehas api --json`, read for its features and not for its answer:
    /// the object is read whatever the exit says, since tehas prints it
    /// even on a stale status. An answer that is no object is a refusal to
    /// say, kept apart from a command that broke; see [`ApiOutcome`].
    pub async fn api_outcome(&self) -> ApiOutcome {
        match self.api().await {
            Err(e) => ApiOutcome::Broken(format!("tehas api: {e}")),
            Ok(out) => match std::str::from_utf8(&out.stdout) {
                Err(_) => ApiOutcome::Broken("tehas api: its answer is not UTF-8".to_owned()),
                Ok(text) => match Api::parse(text.trim()) {
                    Ok(api) => ApiOutcome::Named(api),
                    Err(_) => {
                        let said = bounded::quoted(&first_line(&out.stdout));
                        ApiOutcome::Silent(format!("tehas api: it said {said}"))
                    }
                },
            },
        }
    }

    /// `tehas disk [--full] --json`, through the backend's own bound.
    pub async fn disk(&self, full: bool) -> io::Result<Output>
    where
        B: Sync,
    {
        self.backend.disk(self.name, full).await
    }

    /// `tehas refresh --pr <pr> --json`, through the backend's own bound.
    pub async fn refresh(&self, pr: u64) -> io::Result<Output> {
        self.backend.refresh(self.name, pr).await
    }

    /// `tehas start <issue> --json`, through the backend's own bound.
    pub async fn start(&self, issue: u64) -> io::Result<Output> {
        self.backend.start(self.name, issue).await
    }

    /// `tehas history --json`, after `cursor` when there is one, or every
    /// line for a reader that holds no cursor yet, read into its type.
    pub async fn history_read(&self, cursor: Option<&str>) -> Result<History, HistoryFailure> {
        let args = match cursor {
            Some(c) => {
                crate::history_after(c).ok_or_else(|| HistoryFailure::Cursor(c.to_owned()))?
            }
            None => crate::history_all(),
        };
        let out = self
            .backend
            .run(self.name, &args)
            .await
            .map_err(|e| HistoryFailure::Failed(e.to_string()))?;
        if !out.ok() {
            return Err(HistoryFailure::Failed(out.failure()));
        }
        let text = String::from_utf8(out.stdout)
            .map_err(|_| HistoryFailure::Unreadable("not UTF-8".to_owned()))?;
        History::parse(&text).map_err(|e| HistoryFailure::Unreadable(e.to_string()))
    }

    /// `tehas history --json`, every line as tehas printed it, for a reader
    /// that passes the lines on rather than reading them. Its siblings:
    /// [`Factory::history_read`] reads the lines into [`History`],
    /// [`Factory::history_after`] and [`Factory::history_issue`] narrow them.
    pub async fn history(&self) -> io::Result<Output> {
        self.backend.run(self.name, &crate::history_all()).await
    }

    /// `tehas history --json --after <cursor>`. None, and nothing run, for
    /// a cursor [`crate::cursor_shaped`] refuses.
    pub fn history_after(&self, cursor: &str) -> Option<Asked<'a, B>> {
        Some(self.ask(crate::history_after(cursor)?))
    }

    /// `tehas history --json --issue <n>`. None, and nothing run, for a
    /// number [`crate::history_issue`] refuses.
    pub fn history_issue(&self, n: u64) -> Option<Asked<'a, B>> {
        Some(self.ask(crate::history_issue(n)?))
    }

    /// `tehas plugin skills --chat <c> --json`.
    pub async fn plugin_skills(&self, chat: ChatHost) -> io::Result<Output> {
        self.backend
            .run(self.name, &crate::plugin_skills_args(chat))
            .await
    }

    /// `tehas plugin --json`, read for its adapter row (#2506): Some for
    /// the row the factory reports, None when it reports none, and the
    /// words that say why the command did not answer or the answer does
    /// not read. The command answers while the factory holds its plugins;
    /// a factory that refuses it today, and one whose kit knows no such
    /// command, are each a true answer named by its exit, not a fault of
    /// the reader. The read asks nothing and writes nothing on the
    /// factory.
    pub async fn plugin_read(&self) -> Result<Option<crate::AdapterRow>, ReadFailure> {
        const PLUGIN: &str = "tehas plugin";
        let out = self
            .backend
            .run(self.name, &crate::plugin_args())
            .await
            .map_err(|e| ReadFailure::failed(PLUGIN, e))?;
        if !out.ok() {
            return Err(ReadFailure::failed(PLUGIN, out.failure()));
        }
        // The failure names the command once, as every typed read here
        // does: the answer is parsed as it is, not through a reader that
        // names it too.
        let text = std::str::from_utf8(&out.stdout)
            .map_err(|_| ReadFailure::unreadable(PLUGIN, "not UTF-8"))?;
        crate::AdapterRow::parse(text.trim()).map_err(|e| ReadFailure::unreadable(PLUGIN, e))
    }

    /// `tehas host-message list --json`.
    pub async fn host_message_list(&self) -> io::Result<Output> {
        self.backend
            .run(self.name, &crate::host_message_list())
            .await
    }

    /// `tehas host-message list --json`, read into its type: the messages
    /// the factory shows, or the words that say why it did not answer. Its
    /// sibling [`Factory::host_message_list`] gives the raw output.
    pub async fn host_message_list_read(&self) -> Result<crate::HostMessages, ReadFailure> {
        const LIST: &str = "tehas host-message list";
        let out = self
            .host_message_list()
            .await
            .map_err(|e| ReadFailure::failed(LIST, e))?;
        if !out.ok() {
            return Err(ReadFailure::failed(LIST, out.failure()));
        }
        let text = std::str::from_utf8(&out.stdout)
            .map_err(|_| ReadFailure::unreadable(LIST, "not UTF-8"))?;
        crate::HostMessages::parse(text).map_err(|e| ReadFailure::unreadable(LIST, e))
    }

    /// `tehas host-message clear <id>`. None, and nothing run, for an id
    /// tehas would refuse.
    pub fn host_message_clear(&self, id: &str) -> Option<Asked<'a, B>> {
        Some(self.ask(crate::host_message_clear(id)?))
    }

    /// `tehas host-message set`. None, and nothing run, for a message tehas
    /// would refuse or change.
    pub fn host_message_set(&self, message: &HostMessageSet) -> Option<Asked<'a, B>> {
        Some(self.ask(message.args()?))
    }

    /// `tehas order --json`, `tehas order clear --json` or `tehas order set
    /// ... --json`. None, and nothing run, for an order tehas would refuse.
    pub fn order(&self, ask: &OrderAsk) -> Option<Asked<'a, B>> {
        Some(self.ask(order_args(ask)?))
    }

    /// `tehas answer <issue> <choice> --by <login> --json`, or with
    /// `--text <file>` for a reply in words: the answer to the question the
    /// issue waits on, for the next poll. Read what it said with
    /// [`AnswerAsk::outcome`].
    pub fn answer(&self, ask: &AnswerAsk) -> Asked<'a, B> {
        let mut asked = self.ask(answer_args(ask));
        if let Choice::Text(words) = &ask.choice {
            asked.input = Some(words.clone().into_bytes());
        }
        asked
    }

    /// `tehas question <issue> --json`: the question the issue waits on and
    /// the choices it offers, each in the word [`Factory::answer`] takes.
    /// None, and nothing run, for an issue number tehas would refuse. Read
    /// what it said with [`QuestionOutcome::read`].
    pub fn question(&self, issue: u64) -> Option<Asked<'a, B>> {
        Some(self.ask(question_args(issue)?))
    }

    /// `tehas session start --login <login> --author <author> --json`,
    /// with `token`, the person's GitHub user access token, on standard
    /// input and nowhere else: the login's sandbox, a new one or the one
    /// that runs, which then takes the token. A login, an author or a
    /// token tehas would refuse runs nothing.
    pub async fn session_start(
        &self,
        login: &str,
        author: &str,
        token: &[u8],
    ) -> Result<SessionStarted, SessionFailure> {
        let args = crate::session::session_start_args(login, author).ok_or_else(|| {
            SessionFailure::Refused("a login or an author tehas would refuse".to_owned())
        })?;
        let out = self.with_token(&args, token).await?;
        session::started(&out)
    }

    /// `tehas session token <name> --json`, with `token` on standard
    /// input: the session's token file rewritten, before the one it holds
    /// expires.
    pub async fn session_token(&self, name: &str, token: &[u8]) -> Result<(), SessionFailure> {
        let args = crate::session::session_token_args(name).ok_or_else(|| unnamed(name))?;
        let out = self.with_token(&args, token).await?;
        match out.status {
            Some(0) => Ok(()),
            Some(3) => Err(SessionFailure::Gone),
            _ => Err(session::other_exit(&out)),
        }
    }

    /// `tehas session check <name> --json`: whether the clone holds work
    /// that is not on GitHub. Exit 3 with the answer is "not clean".
    pub async fn session_check(&self, name: &str) -> Result<SessionCheck, SessionFailure> {
        let args = crate::session::session_check_args(name).ok_or_else(|| unnamed(name))?;
        let out = self.session_run(&args).await?;
        match out.status {
            Some(0) => session::answer(&out),
            Some(3) => session::answer(&out).map_err(|_| SessionFailure::Gone),
            _ => Err(session::other_exit(&out)),
        }
    }

    /// `tehas session save <name> --json`: the work pushed as the person,
    /// to its rescue branch, and the session ended. A failed push is
    /// [`SessionFailure::Failed`] and leaves the session as it was.
    pub async fn session_save(&self, name: &str) -> Result<SessionSaved, SessionFailure> {
        let args = crate::session::session_save_args(name).ok_or_else(|| unnamed(name))?;
        let out = self.session_run(&args).await?;
        match out.status {
            Some(0) => session::answer(&out),
            Some(3) => Err(SessionFailure::Gone),
            _ => Err(session::other_exit(&out)),
        }
    }

    /// `tehas session end <name> [--discard] --json`. Without `discard`
    /// a session that holds work is [`SessionFailure::Unclean`]; one that
    /// is gone answers as ended.
    pub async fn session_end(
        &self,
        name: &str,
        discard: bool,
    ) -> Result<SessionEnded, SessionFailure> {
        let args = crate::session::session_end_args(name, discard).ok_or_else(|| unnamed(name))?;
        let out = self.session_run(&args).await?;
        match out.status {
            Some(0) => session::answer(&out),
            Some(3) => Err(SessionFailure::Unclean),
            _ => Err(session::other_exit(&out)),
        }
    }

    async fn session_run(&self, args: &[String]) -> Result<Output, SessionFailure> {
        self.backend
            .run(self.name, args)
            .await
            .map_err(|e| SessionFailure::Failed(e.to_string()))
    }

    /// Run `args` with `token` on standard input. The token is checked and
    /// never shown: a refusal names it only as the token.
    async fn with_token(&self, args: &[String], token: &[u8]) -> Result<Output, SessionFailure> {
        if !session::token_ok(token) {
            return Err(SessionFailure::Refused(
                "the token is not one line of printable ASCII".to_owned(),
            ));
        }
        self.backend
            .run_input(self.name, args, token)
            .await
            .map_err(|e| SessionFailure::Failed(e.to_string()))
    }

    fn ask(&self, args: Vec<String>) -> Asked<'a, B> {
        Asked {
            factory: *self,
            args,
            input: None,
        }
    }
}

/// A command whose arguments were accepted, not yet run: await
/// [`Asked::run`]. The methods that can refuse their input return it, so a
/// caller says why it asked nothing before anything runs.
pub struct Asked<'a, B> {
    factory: Factory<'a, B>,
    args: Vec<String>,
    /// What goes on the command's standard input; None for every command
    /// but an answer in words, which runs as before with none.
    input: Option<Vec<u8>>,
}

impl<B: Backend> Asked<'_, B> {
    pub async fn run(self) -> io::Result<Output> {
        let (backend, name) = (self.factory.backend, self.factory.name);
        match &self.input {
            None => backend.run(name, &self.args).await,
            Some(input) => backend.run_input(name, &self.args, input).await,
        }
    }

    /// Run this ask (one of [`Factory`]'s history asks, whose arguments
    /// this holds) and read its answer into [`History`], naming itself in
    /// the reason. As [`Factory::history_read`], the exit must say it
    /// answered.
    pub async fn run_history(self) -> Result<History, ReadFailure> {
        let shown = shown(&self.args);
        let out = match self.run().await {
            Err(e) => return Err(ReadFailure::failed(&shown, e)),
            Ok(out) => out,
        };
        if !out.ok() {
            return Err(ReadFailure::failed(&shown, out.failure()));
        }
        History::read(&shown, &out.stdout).map_err(|e| ReadFailure::unreadable(&shown, e))
    }

    /// The same run, read as [`HistoryLines`]: every line as tehas printed
    /// it, for a reader that passes the lines on rather than reading them.
    pub async fn run_history_lines(self) -> Result<HistoryLines, ReadFailure> {
        let shown = shown(&self.args);
        let out = match self.run().await {
            Err(e) => return Err(ReadFailure::failed(&shown, e)),
            Ok(out) => out,
        };
        if !out.ok() {
            return Err(ReadFailure::failed(&shown, out.failure()));
        }
        HistoryLines::read(&shown, &out.stdout).map_err(|e| ReadFailure::unreadable(&shown, e))
    }

    /// Run this answer ask (one of [`Factory::answer`], whose arguments
    /// this holds) and read what the factory said with
    /// [`AnswerAsk::outcome`], naming the command in the reason when it did
    /// not run at all. As [`Asked::run_history`] for the history asks.
    pub async fn run_answer(self, ask: &AnswerAsk) -> Result<AnswerOutcome, String> {
        let out = match self.run().await {
            Err(e) => return Err(format!("tehas answer: {e}")),
            Ok(out) => out,
        };
        ask.outcome(&out)
    }

    /// Run this question ask (one of [`Factory::question`], whose arguments
    /// this holds) and read the question the issue waits on with
    /// [`QuestionOutcome::read`], naming the command in the reason when it
    /// did not run at all. The same run as [`Asked::run_answer`].
    pub async fn run_question(self, issue: u64) -> Result<QuestionOutcome, String> {
        let out = match self.run().await {
            Err(e) => return Err(format!("tehas question: {e}")),
            Ok(out) => out,
        };
        QuestionOutcome::read(issue, &out)
    }
}

/// Quote one word for a shell line: single quotes, with every single quote
/// in the word closed, escaped and reopened, so the shell hands it on as one
/// word, unchanged. A backend that runs `tehas` through a shell (ssh joins
/// its arguments into one line for the far side's shell) quotes each
/// argument with it, since some carry free text (a limit's reason, a host
/// message). The one copy in the workspace: provision's host steps and
/// millwright's ssh backend use it.
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// How a command is named in a reason: `tehas` and the arguments this crate
/// built for it, as one line (`tehas disk --cycles --json`). The readers'
/// reasons name the command they read by it, so the callers name it the
/// same way without spelling it themselves.
pub fn shown(args: &[String]) -> String {
    format!("tehas {}", args.join(" "))
}

/// `tehas api --json`, read from what the command gave back, a command that
/// did not run included, and found fit to manage: the release and the
/// features, with [`Api::check_manageable`] applied, or the words that say
/// why it did not answer or why the factory is not one industry manages,
/// every reason naming the command `tehas api`. For a caller that runs the
/// probe itself through the handle's raw [`Factory::api`] and must refuse a
/// factory it cannot manage before it acts: millwright's start gate, which
/// starts work only where every feature in [`crate::NEEDED`] is listed.
/// Its siblings: [`Factory::api_read`] runs the command too and leaves the
/// features unchecked, [`Factory::api_outcome`] reads the answer for the
/// names of its features and not for its verdict.
pub fn api_read_ok(answer: io::Result<Output>) -> Result<Api, ReadFailure> {
    const API: &str = "tehas api";
    let out = answer.map_err(|e| ReadFailure::failed(API, e))?;
    if !out.ok() {
        return Err(ReadFailure::failed(API, out.failure()));
    }
    let text =
        std::str::from_utf8(&out.stdout).map_err(|_| ReadFailure::unreadable(API, "not UTF-8"))?;
    let api = Api::parse(text.trim()).map_err(|e| ReadFailure::unreadable(API, e))?;
    api.check_manageable()
        .map_err(|e| ReadFailure::failed(API, e))?;
    Ok(api)
}

/// The arguments after `tehas` for `tehas api --json`.
pub fn api_args() -> Vec<String> {
    words(&["api", "--json"])
}

/// The arguments after `tehas` for `tehas status --json`.
pub(crate) fn status_args() -> Vec<String> {
    words(&["status", "--json"])
}

/// The arguments after `tehas` for `tehas status`, the text a person reads.
pub(crate) fn status_text_args() -> Vec<String> {
    words(&["status"])
}

/// The arguments after `tehas` for `tehas update --to <tag>`. The tag is
/// the caller's checked name.
pub fn update_args(tag: &str) -> Vec<String> {
    words(&["update", "--to", tag])
}

/// The arguments after `tehas` for `tehas update --check`: what an update
/// would do. It reads the list of the releases from the code host and
/// changes nothing on the factory; [`update_check_failed`] reads its answer.
/// No `--to`: a 2.2 release that names an upstream refuses one below v2.2
/// before it reads anything.
pub fn update_check_args() -> Vec<String> {
    words(&["update", "--check"])
}

/// Whether `tehas update --check`, which ended with `status` and printed
/// `stdout`, asked for the list of the releases and did not get it. It names
/// the installed release once it holds the list, and never before. Without
/// that line it did not ask when it ends 0 or 3, as a factory that updates
/// from its platform checkout does (`TEHAS_UPDATE_FROM=git`), nor when it
/// ends 78: it refuses a setting on its machine. It ends 1 when the list
/// cannot be read, and also, with that line, when it found something an
/// update does not fix, such as a tool of the host.
pub fn update_check_failed(status: Option<i32>, stdout: &[u8]) -> bool {
    !matches!(status, Some(0 | 3 | 78))
        && !String::from_utf8_lossy(stdout)
            .lines()
            .any(|line| line.starts_with("release: installed "))
}

/// The arguments after `tehas` for `tehas update --pending`: the follow-ups
/// an install recorded, and nothing else.
pub fn update_pending_args() -> Vec<String> {
    words(&["update", "--pending"])
}

/// The arguments after `tehas` for `tehas labels`: make the labels the
/// factory's table names that its repository lacks, then pin each granting
/// label to its id. It exits 0 only when every granting label is pinned
/// (it saves each pin before it returns), 78 when its pins cannot be read
/// or the tickets handle cannot open, and 1 otherwise.
pub fn labels_args() -> Vec<String> {
    words(&["labels"])
}

/// The arguments after `tehas` for `tehas limit --json`.
pub(crate) fn limit_args() -> Vec<String> {
    words(&["limit", "--json"])
}

/// The arguments after `tehas` for `tehas limit clear`.
pub(crate) fn limit_clear_args() -> Vec<String> {
    words(&["limit", "clear"])
}

/// The arguments after `tehas` for `tehas wake`.
pub(crate) fn wake_args() -> Vec<String> {
    words(&["wake"])
}

/// The arguments after `tehas` for `tehas drain --json`.
pub(crate) fn drain_args() -> Vec<String> {
    words(&["drain", "--json"])
}

/// The arguments after `tehas` for `tehas drain --wait <seconds> --json`.
pub(crate) fn drain_wait_args(seconds: u32) -> Vec<String> {
    words(&["drain", "--wait", &seconds.to_string(), "--json"])
}

/// The arguments after `tehasbot` for `tehasbot clean [--dry-run]`, the
/// factory's own cleaner (host/docs/api.md, "tehasbot clean", feature
/// [`CLEAN`](crate::CLEAN)). It is not `--json`: its log lines are the
/// contract, and a real run closes with `clean: freed <n> bytes`.
pub fn clean_args(dry_run: bool) -> Vec<String> {
    let mut out = words(&["clean"]);
    if dry_run {
        out.push("--dry-run".to_owned());
    }
    out
}

/// The arguments after `tehas` for `tehas state unpack [--rehearse] -`,
/// which reads the archive on standard input. A rehearsal archive is
/// refused unless the flag is given too.
pub fn state_unpack_args(rehearse: bool) -> Vec<String> {
    state_move("unpack", rehearse)
}

/// The arguments after `tehas` for `tehas state pack [--rehearse] -`, which
/// writes the archive to standard output.
pub fn state_pack_args(rehearse: bool) -> Vec<String> {
    state_move("pack", rehearse)
}

fn state_move(verb: &str, rehearse: bool) -> Vec<String> {
    let mut out = words(&["state", verb]);
    if rehearse {
        out.push("--rehearse".to_owned());
    }
    out.push("-".to_owned());
    out
}

/// Why a typed read of a factory's answer gave nothing ([`Factory::limit_read`],
/// [`Factory::drain_read`], [`Factory::api_read`], [`Factory::status_read`],
/// [`Factory::status_read_any`], [`Factory::limit_clear_ok`]). It names its
/// command, as the callers' words
/// always did: what a person reads says which `tehas` command it is
/// (`tehas limit: <why>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadFailure {
    /// The command did not run, or the factory refused it.
    Failed { command: String, reason: String },
    /// It answered, and the answer does not read. The drain an answer of
    /// its own placed stands for all that.
    Unreadable { command: String, reason: String },
}

impl ReadFailure {
    pub(crate) fn failed(command: &str, reason: impl std::fmt::Display) -> Self {
        ReadFailure::Failed {
            command: command.to_owned(),
            reason: reason.to_string(),
        }
    }

    pub(crate) fn unreadable(command: &str, reason: impl std::fmt::Display) -> Self {
        ReadFailure::Unreadable {
            command: command.to_owned(),
            reason: reason.to_string(),
        }
    }
}

impl std::fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (command, reason) = match self {
            ReadFailure::Failed { command, reason }
            | ReadFailure::Unreadable { command, reason } => (command, reason),
        };
        write!(f, "{command}: {reason}")
    }
}

/// What `tehas api --json` gave a reader that asks about its features
/// ([`Factory::api_outcome`]). The three are kept apart because a factory
/// that names no feature is the common case and its refusal is no fault,
/// while a command that hung or printed no object has to be diagnosable
/// from the one line its caller logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiOutcome {
    /// It printed the object, and this read it.
    Named(Api),
    /// It printed, but no object this reads: what it printed, one line of
    /// it, after the command's name.
    Silent(String),
    /// It did not run, or printed bytes that are no text: why, after the
    /// command's name.
    Broken(String),
}

/// The first line of `bytes` that holds something, trimmed and cut to
/// [`ANSWER_LINE_MAX`] characters: what one line of an answer costs a log,
/// the bound the adapters put on a line of an error.
fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    line.trim().chars().take(ANSWER_LINE_MAX).collect()
}

/// `text`, a factory's own words, as one line of a log: each control
/// character a space, and cut to [`REASON_LINE_MAX`] characters.
fn one_line(text: &str) -> String {
    let line = text.replace(char::is_control, " ");
    bounded::cut(&line, REASON_LINE_MAX)
}

/// Room for an exit status and the two error lines a backend may keep, each
/// of 200 characters.
const REASON_LINE_MAX: usize = 500;

/// The most `tehas limit --json` may answer, in bytes. An answer is five
/// short fields and a reason of at most 200 characters.
const LIMIT_ANSWER_MAX: usize = 8 * 1024;

/// The most of a first line of an answer kept in a reason.
const ANSWER_LINE_MAX: usize = 200;

/// What is asked of the factory's start order.
/// Why [`Factory::history_read`] has no history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryFailure {
    /// The cursor is not one tehas printed; nothing was run.
    Cursor(String),
    /// The command did not run, or did not end with 0.
    Failed(String),
    /// It answered, and the answer does not read.
    Unreadable(String),
}

impl std::fmt::Display for HistoryFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HistoryFailure::Cursor(c) => write!(f, "the cursor {c:?} is not one tehas printed"),
            HistoryFailure::Failed(e) => write!(f, "failed: {e}"),
            HistoryFailure::Unreadable(e) => write!(f, "does not read: {e}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderAsk {
    Show,
    Clear,
    Set(OrderSet),
}

/// The arguments after `tehas` for `ask`, `--json` included. None for an
/// order tehas would refuse.
pub(crate) fn order_args(ask: &OrderAsk) -> Option<Vec<String>> {
    match ask {
        OrderAsk::Show => Some(crate::order_show()),
        OrderAsk::Clear => Some(crate::order_clear()),
        OrderAsk::Set(set) => {
            let mut args = set.args()?;
            args.push("--json".to_owned());
            Some(args)
        }
    }
}

pub(crate) fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|a| (*a).to_owned()).collect()
}

/// The most options a planning question lists, and so the highest `k` of
/// `option:<k>` (tehas's `api/answer.schema.json`, `answer.option`).
pub(crate) const OPTION_MAX: u8 = 20;

/// The most bytes of words `tehas answer --text -` reads: 1 MiB, as a
/// file (tehas host/docs/api.md, "tehas answer"). More, or none, exits 64.
pub const TEXT_MAX: usize = 1 << 20;

/// The longest account name `--by` takes: GitHub's 39.
pub(crate) const LOGIN_MAX: usize = 39;

/// What a person answers the question an issue waits on, for `tehas answer`
/// (tehas host/docs/api.md, "tehas answer"). A stop takes `Retry`,
/// `RetryText` and `Park`; a planning question takes the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Start the stopped cycle again with the issue and its comments.
    Retry,
    /// Start it again with the issue's text only.
    RetryText,
    /// Leave it stopped, the question answered.
    Park,
    /// The option numbered `k`, from 1, as the question lists it.
    Option(u8),
    /// The option "Update this issue".
    Update,
    /// End the planning session.
    End,
    /// A planning question's answer in words, its own answer and never
    /// beside another choice. It goes to tehas on standard input
    /// (`--text -`), never in the arguments, at most [`TEXT_MAX`] bytes.
    Text(String),
}

impl Choice {
    /// The choice as the word tehas takes, `option:<k>` for an option. None
    /// for [`Choice::Text`], which is a flag and the words, not a word.
    pub fn word(&self) -> Option<String> {
        Some(match self {
            Choice::Retry => "retry".to_owned(),
            Choice::RetryText => "retry-text".to_owned(),
            Choice::Park => "park".to_owned(),
            Choice::Option(k) => format!("option:{k}"),
            Choice::Update => "update".to_owned(),
            Choice::End => "end".to_owned(),
            Choice::Text(_) => return None,
        })
    }

    /// The choice a word names: one of [`Choice::word`]'s, with `<k>`
    /// written as digits with no leading zero, from 1 to [`OPTION_MAX`].
    pub fn from_word(word: &str) -> Option<Choice> {
        Some(match word {
            "retry" => Choice::Retry,
            "retry-text" => Choice::RetryText,
            "park" => Choice::Park,
            "update" => Choice::Update,
            "end" => Choice::End,
            _ => {
                let k = word.strip_prefix("option:")?;
                if k.is_empty() || k.starts_with('0') || !k.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let k: u8 = k.parse().ok()?;
                Choice::Option(k).checked()?
            }
        })
    }

    /// The kind of question this choice answers.
    fn asks(&self) -> QuestionKind {
        match self {
            Choice::Retry | Choice::RetryText | Choice::Park => QuestionKind::Park,
            _ => QuestionKind::Plan,
        }
    }

    /// The word tehas records for this choice in its answer.
    fn recorded(&self) -> ChoiceWord {
        match self {
            Choice::Retry => ChoiceWord::Retry,
            Choice::RetryText => ChoiceWord::RetryText,
            Choice::Park => ChoiceWord::Park,
            Choice::Option(_) => ChoiceWord::Option,
            Choice::Update => ChoiceWord::Update,
            Choice::End => ChoiceWord::End,
            Choice::Text(_) => ChoiceWord::Text,
        }
    }

    /// The choice, when tehas would take it: an option in range, words
    /// that are not empty and at most [`TEXT_MAX`] bytes. A `String` is
    /// UTF-8 already, which tehas asks too.
    fn checked(self) -> Option<Choice> {
        let ok = match &self {
            Choice::Option(k) => (1..=OPTION_MAX).contains(k),
            Choice::Text(words) => !words.is_empty() && words.len() <= TEXT_MAX,
            _ => true,
        };
        ok.then_some(self)
    }
}

/// An answer to ask of `tehas answer`, checked as tehas checks it: an
/// issue number, a choice it takes and an account name for `--by`. Built
/// by [`AnswerAsk::new`] alone, so an answer tehas would refuse as a bad
/// argument is never sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnswerAsk {
    issue: u64,
    choice: Choice,
    by: String,
}

impl AnswerAsk {
    /// None for an issue number past [`crate::ISSUE_MAX`] or 0, an option
    /// out of range, words that are empty or past [`TEXT_MAX`], or a `by`
    /// that is not a GitHub account name. tehas trusts `--by` as the host's
    /// caller, so the caller names the person it acts for.
    pub fn new(issue: u64, choice: Choice, by: &str) -> Option<AnswerAsk> {
        if !crate::session::login_ok(by) || !(1..=crate::ISSUE_MAX).contains(&issue) {
            return None;
        }
        Some(AnswerAsk {
            issue,
            choice: choice.checked()?,
            by: by.to_owned(),
        })
    }

    pub fn issue(&self) -> u64 {
        self.issue
    }

    pub fn choice(&self) -> &Choice {
        &self.choice
    }

    pub fn by(&self) -> &str {
        &self.by
    }

    /// What `tehas answer` said, from its exit status and what it printed
    /// (tehas host/docs/api.md, "tehas answer", Exit). An exit tehas does
    /// not name, or an answer that does not read or is not this one, is an
    /// error: nothing is taken as recorded that tehas did not say it
    /// recorded.
    pub fn outcome(&self, out: &Output) -> Result<AnswerOutcome, String> {
        match out.status {
            Some(0) => {}
            Some(78) => return Ok(AnswerOutcome::NotAllowed),
            Some(3) => return Ok(AnswerOutcome::NothingWaits),
            Some(64) => return Ok(AnswerOutcome::BadArgument),
            Some(1) => return Ok(AnswerOutcome::StoreFailed),
            _ => return Err(format!("tehas answer: {}", out.failure())),
        }
        let text = std::str::from_utf8(&out.stdout)
            .map_err(|_| "tehas answer: its answer is not UTF-8".to_owned())?;
        let answer = Answered::parse(text.trim()).map_err(|e| format!("tehas answer: {e}"))?;
        let r = &answer.answer;
        // Only a person's answer by `tehas answer` is the one asked for: an
        // answer a plugin gave, or one of a kind industry does not know, is
        // never taken as this person's.
        let same_but_kind = answer.issue == self.issue
            && r.how == How::Answer
            && r.choice == self.choice.recorded()
            && r.by.eq_ignore_ascii_case(&self.by)
            && match self.choice {
                Choice::Option(k) => r.option == Some(k),
                _ => true,
            };
        // The answer asked, recorded to a question industry cannot tell is
        // the one it answered: said apart, so it is not taken for another
        // person's answer.
        if same_but_kind && answer.question.kind == QuestionKind::Unknown {
            return Err(format!(
                "tehas answer: it recorded #{} {} to a question of a kind industry does not know",
                self.issue,
                self.choice.word().unwrap_or_else(|| "--text".to_owned())
            ));
        }
        if !(same_but_kind && answer.question.kind == self.choice.asks()) {
            return Err(format!(
                "tehas answer: it recorded another answer than #{} {}",
                self.issue,
                self.choice.word().unwrap_or_else(|| "--text".to_owned())
            ));
        }
        Ok(AnswerOutcome::Recorded {
            replaced: answer.replaced,
        })
    }
}

/// The arguments after `tehas` for `ask`: `answer <issue> <choice> --by
/// <login> --json`, or `answer <issue> --text - --by <login> --json` for
/// words, which go on standard input.
pub(crate) fn answer_args(ask: &AnswerAsk) -> Vec<String> {
    let mut out = vec!["answer".to_owned(), ask.issue.to_string()];
    match &ask.choice {
        Choice::Text(_) => out.extend(["--text".to_owned(), "-".to_owned()]),
        other => out.extend(other.word()),
    }
    out.extend(["--by".to_owned(), ask.by.clone(), "--json".to_owned()]);
    out
}

/// What `tehas answer` said. Each answer but `Recorded` recorded nothing.
/// It is what crosses the gate, so it holds only what
/// [`AnswerAsk::outcome`] checked: what tehas printed stays here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum AnswerOutcome {
    /// 0: the answer asked is recorded, for the next poll to act on.
    /// `replaced`: an answer given before to the same question was
    /// waiting, and this one took its place.
    Recorded { replaced: bool },
    /// 78: `--by` may not authorise work on this factory.
    NotAllowed,
    /// 3: no question of that kind waits on the issue, or it does not offer
    /// that option.
    NothingWaits,
    /// 64: tehas refused an argument.
    BadArgument,
    /// 1: the state store refused, or is not installed.
    StoreFailed,
}

/// What `tehas answer --json` printed (tehas `api/answer.schema.json`,
/// version 1): the answer recorded to the question on record of the issue.
/// A field it does not know is passed over; a required one missing, a value
/// out of the schema's range, or another version, does not read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Answered {
    #[allow(dead_code)] // read to hold the version, as every answer's
    pub(crate) api: crate::V1,
    pub(crate) issue: u64,
    pub(crate) question: AnswerQuestion,
    pub(crate) answer: AnswerRecord,
    pub(crate) replaced: bool,
}

/// The question answered: its comment's id, and whether it is a stop's or a
/// planning question.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct AnswerQuestion {
    pub(crate) id: u64,
    pub(crate) kind: QuestionKind,
}

/// The kind of question that waits on an issue. A kind tehas adds reads as
/// [`QuestionKind::Unknown`], not as an error (docs/contract.md, "Rules for
/// readers and writers"): its question still reads, and offers no choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum QuestionKind {
    /// A stopped ticket's.
    Park,
    /// A planning session's.
    Plan,
    /// A kind industry does not know. It is written back as `unknown`.
    #[serde(other)]
    Unknown,
}

/// What tehas recorded.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct AnswerRecord {
    pub(crate) choice: ChoiceWord,
    /// The number of the option, from 1, of `option` and `update`; None
    /// for the rest. Present in every answer, as null when it is none.
    #[serde(deserialize_with = "present")]
    pub(crate) option: Option<u8>,
    pub(crate) by: String,
    pub(crate) how: How,
    #[allow(dead_code)] // read to hold that it is a time
    pub(crate) at: DateTime<Utc>,
}

/// A choice as tehas records it, with no option number. A word industry
/// does not know reads as `Unknown`, which is no choice industry asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub(crate) enum ChoiceWord {
    Retry,
    RetryText,
    Park,
    Option,
    Update,
    End,
    Text,
    #[serde(other)]
    Unknown,
}

/// How the answer was given: `answer`, a person's by `tehas answer`, or a
/// word industry does not know, which reads and is no person's answer. A
/// plugin answers as `plugin` (tehas 2.1), as the factory's bot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum How {
    Answer,
    #[serde(other)]
    Other,
}

/// A nullable field that must be there all the same: serde takes a missing
/// `Option` as None unless the field names its own reader.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

impl Answered {
    pub(crate) fn parse(json: &str) -> Result<Self, crate::Error> {
        let a: Answered = serde_json::from_str(json)?;
        let r = &a.answer;
        // Whether a word industry does not know takes an option number is
        // not known, so it may come with one or without.
        let numbered = match r.choice {
            ChoiceWord::Option | ChoiceWord::Update => Some(true),
            ChoiceWord::Unknown => None,
            _ => Some(false),
        };
        let problem = if a.issue == 0 {
            Some("issue 0")
        } else if a.question.id == 0 {
            Some("question id 0")
        } else if r.by.is_empty() || r.by.len() > LOGIN_MAX {
            Some("by is no account name")
        } else if numbered.is_some_and(|n| n != r.option.is_some()) {
            Some("an option number where none belongs, or none where one does")
        } else if r.option.is_some_and(|k| !(1..=OPTION_MAX).contains(&k)) {
            Some("an option out of range")
        } else {
            None
        };
        match problem {
            Some(p) => Err(<serde_json::Error as serde::de::Error>::custom(p).into()),
            None => Ok(a),
        }
    }
}

/// The arguments after `tehas` for `question <issue> --json`. None for an
/// issue number past [`crate::ISSUE_MAX`] or 0.
pub(crate) fn question_args(issue: u64) -> Option<Vec<String>> {
    (1..=crate::ISSUE_MAX)
        .contains(&issue)
        .then(|| words(&["question", &issue.to_string(), "--json"]))
}

/// What `tehas question` said of an issue (tehas host/docs/api.md, "tehas
/// question"). It is what crosses the gate. A [`Question`] in it, read by
/// [`QuestionOutcome::read`] or read back from the gate, has passed the
/// same checks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum QuestionOutcome {
    /// 0: this question waits on the issue.
    Waits { question: Question },
    /// 3: no question waits on the issue.
    NothingWaits,
}

/// The question an issue waits on, as `tehas question` gives it. Its fields
/// are read through its methods, and it is made only from what passes
/// [`Question::checked`]: by [`QuestionOutcome::read`], or by reading it
/// back as JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "QuestionWire")]
pub struct Question {
    issue: u64,
    id: u64,
    kind: QuestionKind,
    /// The comment that asked it, when the store has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<u64>,
    #[serde(rename = "askedAt")]
    asked_at: DateTime<Utc>,
    choices: Vec<Offered>,
}

/// A [`Question`] as JSON gives it, before its checks.
#[derive(Deserialize)]
struct QuestionWire {
    issue: u64,
    id: u64,
    kind: QuestionKind,
    #[serde(default)]
    comment: Option<u64>,
    #[serde(rename = "askedAt")]
    asked_at: DateTime<Utc>,
    choices: Vec<Item>,
}

/// One item of a question's choices as JSON gives it: a choice in version
/// 1's shape, or anything else, which a question of a kind industry does
/// not know may list and is passed over unread.
#[derive(Deserialize)]
#[serde(untagged)]
enum Item {
    V1(OfferedWire),
    Other(serde::de::IgnoredAny),
}

impl TryFrom<QuestionWire> for Question {
    type Error = String;

    fn try_from(w: QuestionWire) -> Result<Question, String> {
        Question::checked(w)
    }
}

impl Question {
    /// The question `w` holds, when it is one tehas would give: an issue
    /// and an id from 1, and choices of its own kind, each offered once.
    /// A question of a kind industry does not know reads with no choice:
    /// every item it lists, of any shape, is passed over, never pressed. The one check of a
    /// question, whichever way it is read.
    fn checked(w: QuestionWire) -> Result<Question, String> {
        let choices = match w.kind {
            QuestionKind::Unknown => Vec::new(),
            _ => w
                .choices
                .into_iter()
                .map(|item| match item {
                    Item::V1(o) => Offered::try_from(o),
                    Item::Other(_) => Err("a choice that is no label and word".to_owned()),
                })
                .collect::<Result<Vec<Offered>, String>>()?,
        };
        let problem = if w.issue == 0 {
            Some("issue 0")
        } else if w.id == 0 {
            Some("question id 0")
        } else if w.comment == Some(0) {
            Some("comment id 0")
        } else if choices.iter().any(|c| c.choice.asks() != w.kind) {
            Some("a choice of another kind of question")
        } else if choices
            .iter()
            .enumerate()
            .any(|(i, c)| choices[..i].iter().any(|o| o.choice == c.choice))
        {
            Some("a choice offered twice")
        } else {
            None
        };
        match problem {
            Some(p) => Err(p.to_owned()),
            None => Ok(Question {
                issue: w.issue,
                id: w.id,
                kind: w.kind,
                comment: w.comment,
                asked_at: w.asked_at,
                choices,
            }),
        }
    }

    pub fn issue(&self) -> u64 {
        self.issue
    }

    /// The state store's number of it, given in order and never reused.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The id of the comment on the issue that asked it, when the store
    /// has one.
    pub fn comment(&self) -> Option<u64> {
        self.comment
    }

    pub fn kind(&self) -> QuestionKind {
        self.kind
    }

    pub fn asked_at(&self) -> DateTime<Utc> {
        self.asked_at
    }

    /// Exactly the choices it offers, in the order it lists them. An answer
    /// in words, which a planning question always takes, is not among them.
    /// None for a question of [`QuestionKind::Unknown`].
    pub fn choices(&self) -> &[Offered] {
        &self.choices
    }
}

/// One choice a question offers: the words a person sees, and the choice
/// [`Factory::answer`] sends for it, written as its word. It reads only with
/// words and a word [`Choice::from_word`] takes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "OfferedWire")]
pub struct Offered {
    label: String,
    #[serde(serialize_with = "choice_word")]
    choice: Choice,
}

/// An [`Offered`] as JSON gives it, before its checks.
#[derive(Deserialize)]
struct OfferedWire {
    label: String,
    choice: String,
}

impl TryFrom<OfferedWire> for Offered {
    type Error = String;

    fn try_from(w: OfferedWire) -> Result<Offered, String> {
        if w.label.is_empty() {
            return Err("a choice with no words".to_owned());
        }
        let choice = Choice::from_word(&w.choice)
            .ok_or_else(|| format!("{:?} is not a choice tehas takes", w.choice))?;
        Ok(Offered {
            label: w.label,
            choice,
        })
    }
}

impl Offered {
    /// The words a person sees.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The choice the answer press sends; never [`Choice::Text`].
    pub fn choice(&self) -> &Choice {
        &self.choice
    }
}

/// A [`Choice`] as its word. An offered choice is never words, which have
/// none.
fn choice_word<S: serde::Serializer>(c: &Choice, s: S) -> Result<S::Ok, S::Error> {
    match c.word() {
        Some(w) => s.serialize_str(&w),
        None => Err(serde::ser::Error::custom(
            "an answer in words is no choice offered",
        )),
    }
}

/// What `tehas question --json` printed (tehas `api/question.schema.json`,
/// version 1). A field it does not know is passed over; a required one
/// missing, or another version, does not read.
#[derive(Deserialize)]
struct Printed {
    #[allow(dead_code)] // read to hold the version, as every answer's
    api: crate::V1,
    issue: u64,
    question: PrintedQuestion,
}

#[derive(Deserialize)]
struct PrintedQuestion {
    id: u64,
    kind: QuestionKind,
    #[serde(default)]
    comment: Option<u64>,
    #[serde(rename = "askedAt")]
    asked_at: DateTime<Utc>,
    choices: Vec<Item>,
}

impl QuestionOutcome {
    /// What `tehas question <issue> --json` said, from its exit status and
    /// what it printed. An exit tehas does not name for an answer, or a
    /// question that does not read, fails [`Question::checked`] or is not
    /// this issue's, is an error: nothing is offered that tehas did not say
    /// it offers.
    pub fn read(issue: u64, out: &Output) -> Result<QuestionOutcome, String> {
        match out.status {
            Some(0) => {}
            Some(3) => return Ok(QuestionOutcome::NothingWaits),
            _ => return Err(format!("tehas question: {}", out.failure())),
        }
        let text = std::str::from_utf8(&out.stdout)
            .map_err(|_| "tehas question: its answer is not UTF-8".to_owned())?;
        let printed: Printed = serde_json::from_str(text.trim())
            .map_err(|e| format!("tehas question: {}", crate::Error::from(e)))?;
        if printed.issue != issue {
            return Err("tehas question: it names another issue".to_owned());
        }
        let p = printed.question;
        let question = Question::checked(QuestionWire {
            issue: printed.issue,
            id: p.id,
            kind: p.kind,
            comment: p.comment,
            asked_at: p.asked_at,
            choices: p.choices,
        })
        .map_err(|e| format!("tehas question: {e}"))?;
        Ok(QuestionOutcome::Waits { question })
    }
}

/// A session name that may not go on an argument list, refused before
/// anything runs.
fn unnamed(name: &str) -> SessionFailure {
    SessionFailure::Refused(format!(
        "{:?} is not a session name industry sends",
        name.chars().take(40).collect::<String>()
    ))
}
