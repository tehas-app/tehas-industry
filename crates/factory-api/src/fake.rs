//! A fake factory for the sandbox's tests (#1848, #1849): a [`Backend`]
//! that keeps sessions as the interface posted on tehas-factory #3424 says
//! `tehas session` does, so the industry's placement and idle rule are
//! tested against it with no factory. Behind the `fake` feature. It models
//! what that interface's "The industry's fake models" lists:
//!
//! - no `sessions` word, no sessions;
//! - one session per login, `"new": false` on a repeat, the token taken;
//! - exit 3 for a full machine and for a login being saved or ended;
//! - an expiring token: save fails with 1 and the session stays;
//! - `check` both ways, and `end` refusing an unclean session without
//!   `--discard`;
//! - `save` naming the branch and what it pushed, the same on a repeat;
//! - `sessions` in `tehas status --json` following start and end;
//! - no token on any argument list: every call is kept, its arguments and
//!   its standard input apart, for a test to look through.
//!
//! `tehas api --json` and `tehas status --json` are tehas's own vendored
//! samples, with the word and the lists set from what the fake holds.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::V1;
use crate::factory::{Backend, Output};
use crate::session::{
    SESSIONS, Session, SessionCheck, SessionEnded, SessionSaved, SessionStarted, WaitAnswer,
    author_ok, login_ok,
};

const API_SAMPLE: &str = include_str!("../../../vendor/tehas/api/api.sample.json");
const STATUS_QUIET: &str = include_str!("../../../vendor/tehas/api/status.quiet.json");
const STATUS_BUSY: &str = include_str!("../../../vendor/tehas/api/status.busy.json");

/// One call the fake was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub factory: String,
    pub args: Vec<String>,
    /// Its standard input, when it was given one.
    pub input: Option<Vec<u8>>,
}

/// The work a session's clone holds that is not on GitHub.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub changes: u32,
    pub stashes: u32,
    /// Branches with commits not pushed.
    pub unpushed: Vec<String>,
    /// Of those, the ones that cannot be pushed as they are, which go as
    /// `sandbox/<login>/<date>-<branch>`.
    pub diverged: Vec<String>,
}

impl Work {
    fn clean(&self) -> bool {
        self.changes == 0 && self.stashes == 0 && self.unpushed.is_empty()
    }
}

#[derive(Clone, Debug)]
struct Kept {
    name: String,
    since: DateTime<Utc>,
    token: Vec<u8>,
    work: Work,
}

#[derive(Debug)]
struct World {
    sessions_word: bool,
    room: usize,
    cycles: u32,
    /// The status says that it lists some of its cycles only.
    cycles_unread: bool,
    now: DateTime<Utc>,
    /// Each person's token, as GitHub would name its account.
    accounts: BTreeMap<Vec<u8>, String>,
    /// Tokens that have expired: a push with one fails.
    expired: Vec<Vec<u8>>,
    sessions: BTreeMap<String, Kept>,
    ending: Vec<String>,
    /// The last save of each login, kept until its next start.
    saved: BTreeMap<String, SessionSaved>,
    /// Saves of each login on each day, for `-2` and onward.
    saves_on: BTreeMap<(String, String), u32>,
    calls: Vec<Call>,
}

/// The fake factory. Every factory name reaches the same one.
#[derive(Debug)]
pub struct FakeFactory(Mutex<World>);

impl FakeFactory {
    /// A factory that has sessions, with room for `room` of them, at `now`.
    pub fn new(room: usize, now: DateTime<Utc>) -> FakeFactory {
        FakeFactory(Mutex::new(World {
            sessions_word: true,
            room,
            cycles: 0,
            cycles_unread: false,
            now,
            accounts: BTreeMap::new(),
            expired: Vec::new(),
            sessions: BTreeMap::new(),
            ending: Vec::new(),
            saved: BTreeMap::new(),
            saves_on: BTreeMap::new(),
            calls: Vec::new(),
        }))
    }

    /// A factory whose tehas does not list `sessions`.
    pub fn without_sessions(now: DateTime<Utc>) -> FakeFactory {
        let f = FakeFactory::new(0, now);
        f.world().sessions_word = false;
        f
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// From now on its status lists some of its cycles only, and says so.
    pub fn lose_cycles(&self) {
        self.world().cycles_unread = true;
    }

    /// `token` is `login`'s, as GitHub would say.
    pub fn person(&self, login: &str, token: &[u8]) {
        self.world()
            .accounts
            .insert(token.to_vec(), login.to_owned());
    }

    /// `token` has expired: a push with it fails.
    pub fn expire(&self, token: &[u8]) {
        self.world().expired.push(token.to_vec());
    }

    /// The factory runs `n` cycles.
    pub fn cycles(&self, n: u32) {
        self.world().cycles = n;
    }

    /// The clock moves to `now`.
    pub fn at(&self, now: DateTime<Utc>) {
        self.world().now = now;
    }

    /// `login`'s session is being saved or ended, or no longer.
    pub fn ending(&self, login: &str, ending: bool) {
        let mut w = self.world();
        w.ending.retain(|l| l != login);
        if ending {
            w.ending.push(login.to_owned());
        }
    }

    /// `login`'s session holds `work`.
    pub fn work(&self, login: &str, work: Work) {
        if let Some(s) = self.world().sessions.get_mut(login) {
            s.work = work;
        }
    }

    /// The sessions running, by login.
    pub fn running(&self) -> Vec<String> {
        self.world().sessions.keys().cloned().collect()
    }

    /// The token `login`'s session holds.
    pub fn token_of(&self, login: &str) -> Option<Vec<u8>> {
        self.world().sessions.get(login).map(|s| s.token.clone())
    }

    /// Every call, in order.
    pub fn calls(&self) -> Vec<Call> {
        self.world().calls.clone()
    }

    /// Whether any argument of any call holds `secret`.
    pub fn argued(&self, secret: &[u8]) -> bool {
        let secret = String::from_utf8_lossy(secret);
        self.world()
            .calls
            .iter()
            .any(|c| c.args.iter().any(|a| a.contains(secret.as_ref())))
    }

    fn answer(&self, factory: &str, args: &[String], input: Option<&[u8]>) -> Output {
        let mut w = self.world();
        w.calls.push(Call {
            factory: factory.to_owned(),
            args: args.to_vec(),
            input: input.map(<[u8]>::to_vec),
        });
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["api", "--json"] => w.api(),
            ["status", "--json"] => w.status(),
            ["session", ..] if !w.sessions_word => said(64, "", "unknown command: session"),
            [
                "session",
                "start",
                "--login",
                login,
                "--author",
                author,
                "--json",
            ] => w.start(login, author, input.unwrap_or_default()),
            ["session", "token", name, "--json"] => w.token(name, input.unwrap_or_default()),
            ["session", "check", name, "--json"] => w.check(name),
            ["session", "save", name, "--json"] => w.save(name),
            ["session", "end", name, "--json"] => w.end(name, false),
            ["session", "end", name, "--discard", "--json"] => w.end(name, true),
            _ => said(64, "", "no such command"),
        }
    }
}

impl Backend for FakeFactory {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        Ok(self.answer(factory, args, None))
    }

    async fn run_input(&self, factory: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
        Ok(self.answer(factory, args, Some(input)))
    }
}

fn said(status: i32, stdout: &str, stderr: &str) -> Output {
    Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: stderr.len(),
    }
}

fn printed<T: serde::Serialize>(status: i32, answer: &T) -> Output {
    said(
        status,
        &serde_json::to_string(answer).unwrap_or_default(),
        "",
    )
}

impl World {
    fn login_of(&self, name: &str) -> Option<String> {
        self.sessions
            .iter()
            .find(|(_, s)| s.name == name)
            .map(|(l, _)| l.clone())
    }

    fn api(&self) -> Output {
        let mut api: Value = serde_json::from_str(API_SAMPLE).unwrap_or_default();
        // The vendored kit's own sample as it is: it names neither plugin
        // word, so the fake stands for a factory of the kit's release,
        // managed with no plugin lines. A test that needs a factory of the
        // plugin fleet names the words itself (#1760).
        if self.sessions_word
            && let Some(features) = api["features"].as_array_mut()
        {
            features.push(json!(SESSIONS));
        }
        said(0, &api.to_string(), "")
    }

    fn status(&self) -> Output {
        let mut status: Value = serde_json::from_str(STATUS_QUIET).unwrap_or_default();
        let busy: Value = serde_json::from_str(STATUS_BUSY).unwrap_or_default();
        let cycle = busy["running"][0].clone();
        if self.cycles_unread {
            status["runningKnown"] = json!(false);
        }
        status["running"] = (0..self.cycles)
            .map(|i| {
                let mut c = cycle.clone();
                c["issue"] = json!(100 + i);
                c["cycle"] = json!(format!("{}-1", 100 + i));
                c
            })
            .collect();
        if self.sessions_word {
            let sessions: Vec<Session> = self
                .sessions
                .iter()
                .map(|(login, s)| Session {
                    name: s.name.clone(),
                    login: login.clone(),
                    since: s.since,
                })
                .collect();
            status["sessions"] = json!(sessions);
        }
        said(0, &status.to_string(), "")
    }

    fn start(&mut self, login: &str, author: &str, token: &[u8]) -> Output {
        if !login_ok(login) || !author_ok(author) || token.is_empty() {
            return said(64, "", "bad login, author or token");
        }
        if self.accounts.get(token).map(String::as_str) != Some(login) {
            return said(64, "", "the token is not this login's");
        }
        if self.ending.iter().any(|l| l == login) {
            return wait("ending");
        }
        let now = self.now;
        if let Some(s) = self.sessions.get_mut(login) {
            s.token = token.to_vec();
            let started = SessionStarted {
                api: V1,
                name: s.name.clone(),
                login: login.to_owned(),
                new: false,
                since: s.since,
            };
            return printed(0, &started);
        }
        if self.sessions.len() >= self.room {
            return wait("full");
        }
        let name = format!("p-{login}");
        self.saved.remove(login);
        self.sessions.insert(
            login.to_owned(),
            Kept {
                name: name.clone(),
                since: now,
                token: token.to_vec(),
                work: Work::default(),
            },
        );
        printed(
            0,
            &SessionStarted {
                api: V1,
                name,
                login: login.to_owned(),
                new: true,
                since: now,
            },
        )
    }

    fn token(&mut self, name: &str, token: &[u8]) -> Output {
        let Some(login) = self.login_of(name) else {
            return said(3, "", "no such session");
        };
        if token.is_empty() {
            return said(64, "", "no token");
        }
        if let Some(s) = self.sessions.get_mut(&login) {
            s.token = token.to_vec();
        }
        said(0, &json!({"api": 1, "name": name}).to_string(), "")
    }

    fn check(&self, name: &str) -> Output {
        let Some(s) = self.login_of(name).and_then(|l| self.sessions.get(&l)) else {
            return said(3, "", "no such session");
        };
        let check = SessionCheck {
            api: V1,
            name: name.to_owned(),
            clean: s.work.clean(),
            changes: s.work.changes,
            stashes: s.work.stashes,
            unpushed: s.work.unpushed.clone(),
        };
        printed(if check.clean { 0 } else { 3 }, &check)
    }

    fn save(&mut self, name: &str) -> Output {
        let Some(login) = self.login_of(name) else {
            // A save repeated after a dropped connection prints the same.
            return match self.saved.values().find(|s| s.name == name) {
                Some(kept) => printed(0, kept),
                None => said(3, "", "no such session"),
            };
        };
        let Some(s) = self.sessions.get(&login).cloned() else {
            return said(3, "", "no such session");
        };
        if self.expired.contains(&s.token) {
            return said(1, "", "push failed: the token has expired");
        }
        let date = self.now.format("%Y-%m-%d").to_string();
        let n = self
            .saves_on
            .entry((login.clone(), date.clone()))
            .or_insert(0);
        *n += 1;
        let base = format!("sandbox/{login}/{date}");
        let branch = if *n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let mut pushed = Vec::new();
        if s.work.changes > 0 || s.work.stashes > 0 {
            pushed.push(branch.clone());
        }
        for b in &s.work.unpushed {
            if s.work.diverged.contains(b) {
                pushed.push(format!("{base}-{b}"));
            } else {
                pushed.push(b.clone());
            }
        }
        let saved = SessionSaved {
            api: V1,
            name: name.to_owned(),
            branch,
            pushed,
            ended: true,
        };
        self.sessions.remove(&login);
        self.saved.insert(login, saved.clone());
        printed(0, &saved)
    }

    fn end(&mut self, name: &str, discard: bool) -> Output {
        let ended = SessionEnded {
            api: V1,
            name: name.to_owned(),
            ended: true,
        };
        let Some(login) = self.login_of(name) else {
            return printed(0, &ended);
        };
        if !discard && self.sessions.get(&login).is_some_and(|s| !s.work.clean()) {
            return said(
                3,
                "",
                "the session holds work; save it, or end it with --discard",
            );
        }
        self.sessions.remove(&login);
        printed(0, &ended)
    }
}

fn wait(word: &str) -> Output {
    printed(
        3,
        &WaitAnswer {
            api: V1,
            wait: word.to_owned(),
        },
    )
}
