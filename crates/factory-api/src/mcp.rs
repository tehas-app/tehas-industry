//! The answers of a factory's read-only MCP server (tehas
//! `host/docs/mcp-server.md`, "Tools"), as industry reads them:
//! `factory_status`, `factory_issues` for one stage and `factory_sessions`.
//!
//! These answers carry no `"api"`. A field shown to a person or used as a
//! hint reads as none when it does not read. A count a decision rests on,
//! such as `queue.building`, does not read at all when it is damaged: read
//! as 0 it would show a busy factory as idle.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::{readable, readable_items};

/// `factory_status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The health: `pass`, `warn` or `fail`. See [`Status::health`].
    #[serde(default, deserialize_with = "readable")]
    pub status: Option<String>,
    /// The health text.
    #[serde(default, deserialize_with = "readable")]
    pub output: Option<String>,
    /// The answer may be more than ten minutes old.
    #[serde(default, deserialize_with = "readable")]
    pub stale: Option<bool>,
    #[serde(default, deserialize_with = "readable")]
    pub paused: Option<bool>,
    /// The repository the factory works, `owner/name`.
    #[serde(default, deserialize_with = "readable")]
    pub repo: Option<String>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub limit: StatusLimit,
    #[serde(default, deserialize_with = "object_or_default")]
    pub queue: Queue,
    /// A cycle that is not an object is left out.
    #[serde(default, deserialize_with = "readable_items")]
    pub cycles: Vec<StatusCycle>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub demand: StatusDemand,
}

impl Status {
    /// A `factory_status` answer. An error names the field that did not
    /// read.
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone()).map_err(|e| format!("factory_status: {e}"))
    }

    /// The health, or an error for an answer that has none: such an answer
    /// says nothing of the factory.
    pub fn health(&self) -> Result<&str, String> {
        self.status
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "factory_status: the answer has no status".to_owned())
    }

    pub fn is_stale(&self) -> bool {
        self.stale == Some(true)
    }

    pub fn is_paused(&self) -> bool {
        self.paused == Some(true)
    }

    /// Whether a cycle builds: `queue.building` counts one, or a cycle
    /// says it runs.
    pub fn building(&self) -> bool {
        self.queue.building.unwrap_or(0) > 0 || self.running() > 0
    }

    /// How many cycles say they run.
    pub fn running(&self) -> usize {
        self.cycles
            .iter()
            .filter(|c| c.running == Some(true))
            .count()
    }
}

/// `factory_status` `limit`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct StatusLimit {
    /// As `tehas status`: `none`, `lasts`, `expired` or `unreadable`.
    #[serde(default, deserialize_with = "readable")]
    pub state: Option<String>,
}

impl StatusLimit {
    /// Whether the limit stops every start.
    pub fn stops(&self) -> bool {
        matches!(self.state.as_deref(), Some("expired" | "unreadable"))
    }
}

/// `factory_status` `queue`. Each count is none when the answer leaves it
/// out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    /// The issues the dispatcher holds in line.
    #[serde(default, deserialize_with = "in_line")]
    pub in_line: Option<u64>,
    #[serde(default, deserialize_with = "building")]
    pub building: Option<u64>,
}

/// `factory_status` `demand`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct StatusDemand {
    #[serde(default, deserialize_with = "waiting")]
    pub waiting: Option<u64>,
}

/// One of `factory_status` `cycles`. Each field is none when it is left out
/// or does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCycle {
    #[serde(default, deserialize_with = "readable")]
    pub issue: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub running: Option<bool>,
    #[serde(default, deserialize_with = "readable")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub step: Option<String>,
    /// RFC 3339, as the server gives it.
    #[serde(default, deserialize_with = "readable")]
    pub started_at: Option<String>,
    /// When the cycle last reported, RFC 3339.
    #[serde(default, deserialize_with = "readable")]
    pub time: Option<String>,
}

/// The value of an object field, or the default when the field is not an
/// object, as a lookup into it would find nothing. Inside an object a field
/// that does not read is an error.
fn object_or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<T, D::Error> {
    match Option::<Value>::deserialize(d)? {
        Some(v @ Value::Object(_)) => serde_json::from_value(v).map_err(serde::de::Error::custom),
        _ => Ok(T::default()),
    }
}

/// A count the server gives as a whole number or as a list of what it
/// counts; none when left out. Anything else is an error naming `field`.
pub fn count(v: &Value, field: &str) -> Result<Option<u64>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{field} is {n}, not a whole number")),
        Value::Array(a) => Ok(Some(a.len() as u64)),
        other => Err(format!("{field} is {other}, not a number or a list")),
    }
}

fn count_of<'de, D: Deserializer<'de>>(d: D, field: &str) -> Result<Option<u64>, D::Error> {
    let v = Option::<Value>::deserialize(d)?.unwrap_or(Value::Null);
    count(&v, field).map_err(serde::de::Error::custom)
}

fn in_line<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    count_of(d, "queue.inLine")
}

fn building<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    count_of(d, "queue.building")
}

fn waiting<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    count_of(d, "demand.waiting")
}

/// `factory_issues` for the stage `stopped`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Stopped {
    /// An issue without a number is left out.
    #[serde(default, deserialize_with = "readable_items")]
    pub stopped: Vec<StageIssue>,
}

impl Stopped {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone()).map_err(|e| format!("factory_issues: {e}"))
    }

    pub fn numbers(&self) -> Vec<u64> {
        self.stopped.iter().map(|i| i.number).collect()
    }
}

/// An issue of a `factory_issues` stage.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageIssue {
    pub number: u64,
    /// RFC 3339, as the server gives it.
    #[serde(default, deserialize_with = "readable")]
    pub updated_at: Option<String>,
}

/// A page of `factory_sessions`, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Sessions {
    /// None when the answer has no list of sessions. A session that is not
    /// an object is left out.
    #[serde(default, deserialize_with = "sessions")]
    pub sessions: Option<Vec<Session>>,
    /// The last id when more remain: pass it as `before`.
    #[serde(default, deserialize_with = "readable")]
    pub next: Option<String>,
}

impl Sessions {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone()).map_err(|e| format!("factory_sessions: {e}"))
    }
}

fn sessions<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Session>>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(items)) => Some(
            items
                .into_iter()
                .filter_map(|v| serde_json::from_value(v).ok())
                .collect(),
        ),
        _ => None,
    })
}

/// One run of `factory_sessions`. Each field is none when it is left out or
/// does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The factory's session id.
    #[serde(default, deserialize_with = "readable")]
    pub id: Option<String>,
    /// `work` or `plan`.
    #[serde(default, deserialize_with = "readable")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub issue: Option<u64>,
    /// How it ended, as a word: `pr`, `refused` and so on.
    #[serde(default, deserialize_with = "readable")]
    pub outcome: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub failed_step: Option<String>,
    /// The pull request it opened or worked on.
    #[serde(default, deserialize_with = "readable")]
    pub pr_url: Option<String>,
    /// When it ended, RFC 3339; none or empty while it runs.
    #[serde(default, deserialize_with = "readable")]
    pub ended: Option<String>,
}

impl Session {
    /// Whether the run has ended: `tehas history` lists only those.
    pub fn has_ended(&self) -> bool {
        self.ended.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// Whether this is a work run: one that says no other kind.
    pub fn is_work(&self) -> bool {
        self.kind.as_deref().is_none_or(|k| k == "work")
    }

    /// Whether this is a start of issue `n` the factory refused before any
    /// step ran.
    pub fn refused_start(&self, n: u64) -> bool {
        self.issue == Some(n)
            && self.outcome.as_deref() == Some("refused")
            && self.failed_step.as_deref().is_none_or(str::is_empty)
    }
}

/// A page of `factory_sessions` with each run kept as the server gave it,
/// for a reader that passes the runs on. A list left out or not a list is
/// no runs.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SessionLines {
    #[serde(default, deserialize_with = "list_or_empty")]
    pub sessions: Vec<Value>,
    #[serde(default, deserialize_with = "readable")]
    pub next: Option<String>,
}

impl SessionLines {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone()).map_err(|e| format!("factory_sessions: {e}"))
    }
}

fn list_or_empty<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    })
}

/// Whether a `factory_sessions` run kept as the server gave it has ended.
pub fn session_ended(run: &Value) -> bool {
    serde_json::from_value::<Session>(run.clone()).is_ok_and(|s| s.has_ended())
}

/// One run of `factory_sessions`, kept as the server gave it, with the keys
/// of `tehas history --json` `.cycles[]` where the two differ. `issue` fills
/// in the number for a run that does not carry it.
pub fn history_line(run: &Value, issue: Option<u64>) -> Value {
    let mut out = Map::new();
    for (k, v) in run.as_object().into_iter().flatten() {
        let key = match k.as_str() {
            "prUrl" => "pr",
            "failedStep" => "step",
            k => k,
        };
        out.insert(key.to_owned(), v.clone());
    }
    if let Some(n) = issue {
        out.entry("issue").or_insert(Value::from(n));
    }
    Value::Object(out)
}
