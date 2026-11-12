//! What the concierge can reach of a factory: its MCP server with a dashboard
//! key and GitHub as a stranger. Nothing here is read while the factory's gate
//! is closed, and what was kept goes when it closes.
//!
//! Errors are this service's own words: a server's text never reaches the
//! model or a visitor.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};

use mcp::Client;
use serde_json::{Map, Value, json};
use tokio::sync::Notify;

use crate::config::Config;
use crate::gate::{self, ALLOWED, Look, Seen, State};
use factory_api::mcp::{overview, status_repo};
use github_client::anonymous::Anonymous;
use queue::ticket;

const KEEP_SECS: i64 = 60;
const STATUS: &str = "factory_status";
const CLOSED: &str = "the concierge is closed for this project";
const UNREAD: &str = "the factory could not be read";

/// What the tools can ask of a factory.
pub trait Facts: Send + Sync {
    fn overview(&self, factory: &str) -> impl Future<Output = Result<Value, String>> + Send;
    fn issue(
        &self,
        factory: &str,
        number: u64,
    ) -> impl Future<Output = Result<Value, String>> + Send;
    fn search(
        &self,
        factory: &str,
        words: &str,
    ) -> impl Future<Output = Result<Value, String>> + Send;
}

/// Whether a factory is open. Apart from [`Facts`], since the server asks this
/// on every request and a tool never does.
pub trait Gated: Send + Sync {
    fn state(&self, factory: &str) -> State;
}

/// Results for a minute, so a burst does not reach the factory or GitHub.
#[derive(Default)]
pub struct Kept {
    entries: HashMap<(String, String), (i64, Value)>,
}

impl Kept {
    pub fn get(&self, factory: &str, what: &str, now: i64) -> Option<Value> {
        let key = (factory.to_owned(), what.to_owned());
        self.entries
            .get(&key)
            .filter(|(at, _)| now - at < KEEP_SECS)
            .map(|(_, v)| v.clone())
    }

    /// Keeps `value`. What has run out goes now, so the map stays as small as
    /// a minute's asking.
    pub fn put(&mut self, factory: &str, what: &str, value: Value, now: i64) {
        self.entries.retain(|_, (at, _)| now - *at < KEEP_SECS);
        self.entries
            .insert((factory.to_owned(), what.to_owned()), (now, value));
    }

    pub fn forget(&mut self, factory: &str) {
        self.entries.retain(|(f, _), _| f != factory);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

struct Site {
    repo: String,
    client: Client,
}

/// The real thing: one client per factory, and each factory's gate.
pub struct Live {
    sites: BTreeMap<String, Site>,
    github: Anonymous,
    gates: Mutex<BTreeMap<String, State>>,
    kept: Mutex<Kept>,
    /// Told when a gate closes outside a round, which nobody else would note.
    closed: Notify,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `v` as an object that says where it came from, and that it is data.
fn marked(v: Value, source: &str) -> Value {
    let mut out = match v {
        Value::Object(o) => o,
        other => Map::from_iter([("value".to_owned(), other)]),
    };
    out.insert("source".to_owned(), json!(source));
    out.insert("untrusted".to_owned(), json!(true));
    Value::Object(out)
}

/// Where an issue stands, in the few words the workshop's ticket page uses,
/// read from what GitHub gave: its state and its labels (`queue::ticket`).
/// The factory's ticket lists are not read, so the two pages cannot tell a
/// visitor different things. A stranger sees no holds and no blockers, so
/// neither is read. A pull request has no stage.
pub fn stage(issue: &Value) -> Option<String> {
    if issue["pull_request"] == json!(true) {
        return None;
    }
    if issue["state"] == "closed" {
        return Some(ticket::says(&ticket::Ticket::Done));
    }
    let labels: BTreeSet<&str> = issue["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    Some(ticket::says(&ticket::read(&labels, &[], false, None)))
}

impl Live {
    /// `keys` holds each factory's dashboard key. One missing stops the
    /// service: a factory without a way in is a setting gone wrong.
    pub fn new(config: &Config, keys: BTreeMap<String, String>) -> Result<Live, String> {
        Live::at(config, keys, Anonymous::new())
    }

    /// The same, with a GitHub of the caller's: the tests' fake.
    pub fn at(
        config: &Config,
        mut keys: BTreeMap<String, String>,
        github: Anonymous,
    ) -> Result<Live, String> {
        let mut sites = BTreeMap::new();
        for (name, f) in &config.concierge.factories {
            let key = keys
                .remove(name)
                .ok_or_else(|| format!("factory {name}: no dashboard key"))?;
            let client =
                Client::new(&f.mcp_url, key).map_err(|e| format!("factory {name}: {e}"))?;
            sites.insert(
                name.clone(),
                Site {
                    repo: f.repo.clone(),
                    client,
                },
            );
        }
        Ok(Live {
            github: github.reserving(sites.len()),
            sites,
            gates: Mutex::new(BTreeMap::new()),
            kept: Mutex::new(Kept::default()),
            closed: Notify::new(),
        })
    }

    /// The gate of `factory` as it stands. A gate nobody has checked for 30
    /// minutes reads as closed, so a round that stopped running cannot leave
    /// a factory open.
    pub fn state(&self, factory: &str) -> State {
        let Some(site) = self.sites.get(factory) else {
            return State::default();
        };
        let stored = locked(&self.gates)
            .get(factory)
            .cloned()
            .unwrap_or_default();
        let nothing = Look {
            repo: Seen::Unknown,
            tools: None,
            repo_said: None,
        };
        gate::next(&stored, &nothing, &site.repo, web_kit::now())
    }

    /// Takes `look` for `factory`, and gives the state it comes to. What was
    /// kept for a factory that is not open goes with it.
    fn take(&self, factory: &str, repo: &str, look: &Look, now: i64) -> State {
        let mut gates = locked(&self.gates);
        let stored = gates.get(factory).cloned().unwrap_or_default();
        let state = gate::next(&stored, look, repo, now);
        gates.insert(factory.to_owned(), state.clone());
        drop(gates);
        if matches!(state, State::Closed { .. }) {
            locked(&self.kept).forget(factory);
        }
        state
    }

    /// One round of the gate, for every factory. A key that lists too much
    /// is asked for nothing more.
    pub async fn check(&self, now: i64) {
        for (name, site) in &self.sites {
            let repo = self.github.visibility(&site.repo).await;
            let tools = site.client.tools().await.ok();
            let scoped = tools
                .as_ref()
                .is_some_and(|t| t.iter().all(|n| ALLOWED.contains(&n.as_str())));
            let repo_said = if scoped {
                let status = site.client.call(STATUS, json!({})).await.ok();
                status.as_ref().and_then(status_repo)
            } else {
                None
            };
            let look = Look {
                repo,
                tools,
                repo_said,
            };
            self.take(name, &site.repo, &look, now);
        }
    }

    /// The visibility check again, just before a filing. Private closes the
    /// factory. An answer that cannot be read leaves the reads to the gate's
    /// 30 minutes, but this filing is told closed: a doubt about visibility
    /// must not end in a public write. Nothing here opens or renews a gate.
    pub async fn recheck(&self, factory: &str, now: i64) -> State {
        let Some(site) = self.sites.get(factory) else {
            return State::default();
        };
        let seen = self.github.visibility(&site.repo).await;
        let look = Look {
            repo: seen,
            tools: None,
            repo_said: None,
        };
        let state = self.take(factory, &site.repo, &look, now);
        if matches!(state, State::Closed { .. }) {
            self.closed.notify_one();
        }
        match (seen, state) {
            (Seen::Public, state) => state,
            (_, State::Open { .. }) => State::Closed {
                why: "unknown".to_owned(),
                since: now,
            },
            (_, state) => state,
        }
    }

    /// When GitHub's allowance renews, if the gate was refused and told.
    pub fn renews(&self) -> Option<i64> {
        self.github.renews()
    }

    /// Ends when a recheck has found a gate closed.
    pub async fn closed_outside_a_round(&self) {
        self.closed.notified().await;
    }

    fn open(&self, factory: &str) -> Result<&Site, String> {
        match (self.sites.get(factory), self.state(factory)) {
            (Some(site), State::Open { .. }) => Ok(site),
            _ => Err(CLOSED.to_owned()),
        }
    }

    fn kept(&self, factory: &str, what: &str) -> Option<Value> {
        locked(&self.kept).get(factory, what, web_kit::now())
    }

    fn keep(&self, factory: &str, what: &str, value: &Value) {
        locked(&self.kept).put(factory, what, value.clone(), web_kit::now());
    }
}

impl Gated for Live {
    fn state(&self, factory: &str) -> State {
        Live::state(self, factory)
    }
}

impl Facts for Live {
    async fn overview(&self, factory: &str) -> Result<Value, String> {
        let site = self.open(factory)?;
        if let Some(v) = self.kept(factory, "overview") {
            return Ok(v);
        }
        let status = site
            .client
            .call(STATUS, json!({}))
            .await
            .map_err(|_| UNREAD.to_owned())?;
        let v = marked(Value::Object(overview(&status)), STATUS);
        self.keep(factory, "overview", &v);
        Ok(v)
    }

    async fn issue(&self, factory: &str, number: u64) -> Result<Value, String> {
        let site = self.open(factory)?;
        let what = format!("issue {number}");
        if let Some(v) = self.kept(factory, &what) {
            return Ok(v);
        }
        let mut found = self.github.issue(&site.repo, number).await?;
        if found["exists"] == json!(true) {
            found["stage"] = json!(stage(&found));
        }
        let v = marked(found, "github");
        self.keep(factory, &what, &v);
        Ok(v)
    }

    async fn search(&self, factory: &str, words: &str) -> Result<Value, String> {
        let site = self.open(factory)?;
        let what = format!("search {words}");
        if let Some(v) = self.kept(factory, &what) {
            return Ok(v);
        }
        let found = self.github.search(&site.repo, words).await?;
        let v = marked(found, "github search");
        self.keep(factory, &what, &v);
        Ok(v)
    }
}
