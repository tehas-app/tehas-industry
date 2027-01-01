//! The answers of a factory's read-only MCP server (tehas
//! `host/docs/mcp-server.md`, "Tools"), as industry reads them:
//! `factory_status`, `factory_sessions`, `factory_session`, `factory_log`,
//! `factory_events` and `factory_decisions`, and the health page the
//! server serves beside them (`GET /health`).
//!
//! These answers carry no `"api"`. A field shown to a person or used as a
//! hint reads as none when it does not read. A count a decision rests on,
//! such as `queue.building`, does not read at all when it is damaged: read
//! as 0 it would show a busy factory as idle.

use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::{nothing_listed, readable, readable_items, readable_needed, whole_or_unread};

/// `factory_status`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The health: `pass`, `warn` or `fail`. See [`Status::health`].
    #[serde(default, deserialize_with = "readable")]
    pub(crate) status: Option<String>,
    /// The health text.
    #[serde(default, deserialize_with = "readable")]
    pub output: Option<String>,
    /// The answer may be more than ten minutes old.
    #[serde(default, deserialize_with = "readable")]
    pub(crate) stale: Option<bool>,
    #[serde(default, deserialize_with = "readable")]
    pub(crate) paused: Option<bool>,
    /// The repository the factory works, `owner/name`.
    #[serde(default, deserialize_with = "readable")]
    pub repo: Option<String>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub limit: StatusLimit,
    #[serde(default, deserialize_with = "object_or_default")]
    pub queue: Queue,
    /// A cycle that is not an object makes the answer unreadable.
    #[serde(default, deserialize_with = "readable_items")]
    pub cycles: Vec<StatusCycle>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub demand: StatusDemand,
}

impl Status {
    /// A `factory_status` answer. An error names the field that did not
    /// read.
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_status: {}", bounded::quoted(&e.to_string())))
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

/// The issues the cycles of a `factory_status` answer name, running or
/// not, or none when the answer cannot say for every cycle: it is stale, it
/// has no list of cycles, or a cycle is not an object or names no issue.
/// A reader that would take an issue for idle when no cycle names it
/// (#1094) reads the labels instead on none.
pub(crate) fn cycle_issues(answer: &Value) -> Option<BTreeSet<u64>> {
    if answer["stale"].as_bool() != Some(false) {
        return None;
    }
    answer["cycles"]
        .as_array()?
        .iter()
        .map(|c| c.as_object()?.get("issue")?.as_u64())
        .collect()
}

/// `factory_decisions`: the dispatcher's last decisions, newest last
/// (tehas `host/docs/mcp-server.md`, "Tools").
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Decisions {
    /// A decision that does not read, or decisions that are not a list,
    /// make the answer unreadable: the stall rule decides from the newest
    /// decision of each issue, and one left out would let an older one pass
    /// for it.
    #[serde(deserialize_with = "readable_items")]
    pub(crate) decisions: Vec<Decision>,
    /// Whether the read reached the start of the log.
    #[serde(default, deserialize_with = "readable")]
    pub(crate) whole: Option<bool>,
}

/// One of `factory_decisions` `decisions`. `issue` and `time` are what the
/// stall rule reads a decision by, so one that is there and does not read
/// (an issue of `"12"`, a time of "soon") makes the decision, and with it
/// the answer, unreadable: left out of the newest, an older one would pass
/// for it. Each other field is none when it is left out or does not read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Decision {
    /// RFC 3339, as the server gives it.
    #[serde(default, deserialize_with = "decision_time")]
    pub(crate) time: Option<String>,
    #[serde(default = "unknown_decision", deserialize_with = "decision_kind")]
    pub decision: DecisionKind,
    #[serde(default, deserialize_with = "readable_needed")]
    pub(crate) issue: Option<u64>,
    /// The dispatcher's reason, masked and cut by the server.
    #[serde(default, deserialize_with = "readable")]
    pub reason: Option<String>,
}

/// What the dispatcher decided. A word tehas adds later reads as
/// [`DecisionKind::Unknown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionKind {
    Start,
    Skip,
    Wait,
    /// It keeps a parked issue parked without starting it.
    Hold,
    /// It dropped a refresh request.
    Drop,
    /// A finish ask the poll took.
    Finish,
    #[serde(other)]
    Unknown,
}

fn unknown_decision() -> DecisionKind {
    DecisionKind::Unknown
}

fn decision_kind<'de, D: Deserializer<'de>>(d: D) -> Result<DecisionKind, D::Error> {
    Ok(readable::<D, DecisionKind>(d)?.unwrap_or(DecisionKind::Unknown))
}

/// `Decision`'s `time`: a string that reads as RFC 3339. One that is
/// there and does not is an error, as the newest decision of an issue is
/// chosen by it.
fn decision_time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match readable_needed::<D, String>(d)? {
        Some(t) => {
            DateTime::parse_from_rfc3339(&t).map_err(serde::de::Error::custom)?;
            Ok(Some(t))
        }
        None => Ok(None),
    }
}

impl Decision {
    /// When, in seconds since the epoch, or none when the answer gave no
    /// time. A time that is there always reads: the field fails the
    /// answer when it does not.
    pub fn at(&self) -> Option<i64> {
        DateTime::parse_from_rfc3339(self.time.as_deref()?)
            .ok()
            .map(|t| t.timestamp())
    }
}

impl Decisions {
    /// A `factory_decisions` answer. One without a list of decisions does
    /// not read.
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_decisions: {}", bounded::quoted(&e.to_string())))
    }

    /// The newest decision of each issue: the last one in the list that
    /// names it, the list running old to new. A newest one that carries no
    /// time leaves the issue unknown: an older decision does not stand for
    /// it, as the rule that reads by it would decide on a stale word.
    pub fn newest(&self) -> BTreeMap<u64, &Decision> {
        let mut newest: BTreeMap<u64, Option<&Decision>> = BTreeMap::new();
        for d in &self.decisions {
            if let Some(n) = d.issue {
                newest.insert(n, d.at().is_some().then_some(d));
            }
        }
        newest
            .into_iter()
            .filter_map(|(n, d)| d.map(|d| (n, d)))
            .collect()
    }
}

/// `factory_status` `limit`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct StatusLimit {
    /// As `tehas status`: `none`, `lasts`, `expired` or `unreadable`.
    #[serde(default, deserialize_with = "readable")]
    pub(crate) state: Option<String>,
}

impl StatusLimit {
    /// Whether the limit stops every start. A state industry does not know
    /// does: only `none`, `lasts` and `ok`, the word of `tehas status`, are
    /// known to let a cycle start.
    pub fn stops(&self) -> bool {
        self.state
            .as_deref()
            .is_some_and(|s| !matches!(s, "none" | "lasts" | "ok"))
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

/// One of `factory_status` `cycles`. `issue` and `running` are what the
/// answer is read by, so one that is there and does not read makes the
/// answer unreadable: a cycle counted as not running would show a busy
/// factory as idle. Each other field is none when it is left out or does
/// not read, as it is shown to a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCycle {
    #[serde(default, deserialize_with = "readable_needed")]
    pub issue: Option<u64>,
    #[serde(default, deserialize_with = "readable_needed")]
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
/// counts; none when left out. Anything else is an error that names `field`
/// and the kind of the value, and quotes nothing of it: the error is
/// printed, and a text may hold control signs.
pub(crate) fn count(v: &Value, field: &str) -> Result<Option<u64>, String> {
    let kind = match v {
        Value::Null => return Ok(None),
        Value::Number(n) => match n.as_u64() {
            Some(n) => return Ok(Some(n)),
            None => return Err(format!("{field} is not a whole number")),
        },
        Value::Array(a) => return Ok(Some(a.len() as u64)),
        Value::Bool(_) => "true or false",
        Value::String(_) => "a text",
        Value::Object(_) => "an object",
    };
    Err(format!("{field} is {kind}, not a number or a list"))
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

/// A page of `factory_sessions`, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Sessions {
    /// None when the answer leaves the list out; its readers say so, never
    /// that the factory made no run. A list that is there must be a list
    /// (null among them) whose every run reads: the workshop's runs page
    /// and `industry-mcp refused` answer from these runs, and a run left
    /// out would be a run the factory never made.
    #[serde(default, deserialize_with = "sessions")]
    pub sessions: Option<Vec<Session>>,
    /// The last id when more remain: pass it as `before`.
    #[serde(default, deserialize_with = "readable")]
    pub next: Option<String>,
}

impl Sessions {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_sessions: {}", bounded::quoted(&e.to_string())))
    }
}

fn sessions<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Session>>, D::Error> {
    // The list is read whole or the answer does not; only the field left
    // out is none, which serde's `default` gives, never this.
    readable_items::<D, Session>(d).map(Some)
}

/// One run of `factory_sessions`. The fields its readers decide by, `id`,
/// `kind`, `issue`, `outcome`, `failed_step` and `ended`, fail the page
/// when they are there and do not read: a run left out of the page would
/// be a run the factory never made, and a run whose time does not read
/// would pass for one still running. Each other field is none when it is
/// left out or does not read, as it is shown to a person.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The factory's session id.
    #[serde(default, deserialize_with = "readable_needed")]
    pub id: Option<String>,
    /// `work` or `plan`.
    #[serde(default, deserialize_with = "readable_needed")]
    pub(crate) kind: Option<String>,
    #[serde(default, deserialize_with = "readable_needed")]
    pub issue: Option<u64>,
    /// How it ended, as a word: `pr`, `refused` and so on.
    #[serde(default, deserialize_with = "readable_needed")]
    pub(crate) outcome: Option<String>,
    #[serde(default, deserialize_with = "readable_needed")]
    pub(crate) failed_step: Option<String>,
    /// The kind of failure, in tehas's words.
    #[serde(default, deserialize_with = "readable")]
    pub failure_kind: Option<String>,
    /// What the factory found to be the failure's cause.
    #[serde(default, deserialize_with = "readable")]
    pub failure_cause: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub park_reason: Option<String>,
    /// The pull request it opened or worked on.
    #[serde(default, deserialize_with = "readable")]
    pub pr_url: Option<String>,
    /// When it ended, RFC 3339; none or empty while it runs.
    #[serde(default, deserialize_with = "ended_time")]
    pub ended: Option<String>,
    /// Its logs, when the page lists them; none when it does not.
    #[serde(default, deserialize_with = "items_or_none")]
    pub logs: Option<Vec<SessionLog>>,
}

/// `Session`'s `ended`: empty while the run runs, else a string that reads
/// as RFC 3339. A time that is there and does not is an error: the run
/// would pass for one still running, and a refused answer would rest on
/// that.
fn ended_time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    match readable_needed::<D, String>(d)? {
        Some(t) if t.is_empty() => Ok(Some(t)),
        Some(t) => {
            DateTime::parse_from_rfc3339(&t).map_err(serde::de::Error::custom)?;
            Ok(Some(t))
        }
        None => Ok(None),
    }
}

impl Session {
    /// Whether the run has ended: `tehas history` lists only those.
    pub(crate) fn has_ended(&self) -> bool {
        self.ended.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// How it ended, as a word: `pr`, `parked`, `failed`, `refused` and so
    /// on. None while it runs.
    pub fn outcome(&self) -> Option<&str> {
        self.outcome.as_deref()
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
/// for a reader that passes the runs on. The list is read whole, as in
/// [`Sessions`]: left out, null or not a list, the answer does not read.
/// A reader that filters the runs does it by [`session_ended`], which does
/// not read for a run that is not a [`Session`], so one is never dropped
/// without a word.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SessionLines {
    #[serde(deserialize_with = "readable_items")]
    pub sessions: Vec<Value>,
    #[serde(default, deserialize_with = "readable")]
    pub next: Option<String>,
}

impl SessionLines {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_sessions: {}", bounded::quoted(&e.to_string())))
    }
}

/// Whether a `factory_sessions` run kept as the server gave it has ended.
/// A run that does not read as a [`Session`] does not read: its deciding
/// fields are read whole there, so a reader that filters runs by this
/// never passes a bad one by as one still running.
pub fn session_ended(run: &Value) -> Result<bool, String> {
    serde_json::from_value::<Session>(run.clone())
        .map(|s| s.has_ended())
        .map_err(|e| format!("factory_sessions: {}", bounded::quoted(&e.to_string())))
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

/// `factory_status` with each part kept for a reader that prints it whole,
/// as `industry-mcp status` does. Fields shown to a person read as none
/// when they do not read; `limit`, `queue`, `demand` and `platform` are
/// their objects as given, or empty when not an object.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusLines {
    /// The health. See [`StatusLines::health`].
    #[serde(default, deserialize_with = "readable")]
    pub(crate) status: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub output: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub stale: Option<bool>,
    #[serde(default, deserialize_with = "readable")]
    pub paused: Option<bool>,
    /// Why the dispatcher starts nothing. None when nothing holds it, and
    /// when its last report is missing or old.
    #[serde(default, deserialize_with = "readable")]
    pub hold: Option<crate::Hold>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub limit: Map<String, Value>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub queue: Map<String, Value>,
    /// A cycle that is not an object makes the answer unreadable.
    #[serde(default, deserialize_with = "readable_items")]
    pub cycles: Vec<StatusCycle>,
    /// The planning turns, as [`crate::Status::planning`] reads them: some
    /// empty list when left out, none when there and not read whole, and
    /// the rest of the answer still reads.
    #[serde(default = "nothing_listed", deserialize_with = "whole_or_unread")]
    pub planning: Option<Vec<Planning>>,
    #[serde(default, deserialize_with = "object_or_default")]
    pub demand: Map<String, Value>,
    /// Whether the factory's tehas is behind its upstream, and the like.
    #[serde(default, deserialize_with = "object_or_default")]
    pub platform: Map<String, Value>,
    #[serde(default, deserialize_with = "readable")]
    pub repo: Option<String>,
    /// When the answer was made, RFC 3339.
    #[serde(default, deserialize_with = "readable")]
    pub generated_at: Option<String>,
    /// The keys this type does not read, with their values.
    #[serde(flatten)]
    pub(crate) rest: Map<String, Value>,
}

impl StatusLines {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_status: {}", bounded::quoted(&e.to_string())))
    }

    /// The health, or an error for an answer that has none, as
    /// [`Status::health`].
    pub fn health(&self) -> Result<&str, String> {
        self.status
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "factory_status: the answer has no status".to_owned())
    }

    /// The keys of the answer this type does not read, less those that say
    /// nothing of the factory: the answer's version and its time.
    pub fn more(&self) -> Vec<&str> {
        self.rest
            .keys()
            .map(String::as_str)
            .filter(|k| !matches!(*k, "api" | "time"))
            .collect()
    }
}

/// One of `factory_status` `planning`: an open planning session, given as
/// its issue number or as an object with `issue` (or `number`) and `turn`.
/// Anything else reads with neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Planning {
    pub issue: Option<u64>,
    pub turn: Option<u64>,
}

impl<'de> Deserialize<'de> for Planning {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        Ok(Planning {
            issue: v["issue"]
                .as_u64()
                .or_else(|| v["number"].as_u64())
                .or_else(|| v.as_u64()),
            turn: v["turn"].as_u64(),
        })
    }
}

/// How old the health page may be and still be believed, as `tehas status`
/// believes it: ten minutes.
pub(crate) const HEALTH_STALE_SECONDS: i64 = 600;

/// A `factory_status` answer from the factory's health page (`GET /health`,
/// tehas `tehasbot health`), at `now`, seconds since the epoch. The page
/// keeps the queue, the cycles, the demand, the limit and the pause under
/// `checks`. A page whose time is missing, unreadable or more than
/// [`HEALTH_STALE_SECONDS`] before `now` is stale, and so is one that names
/// its cycles in `checks.unknown`, the list of what it could not read (tehas
/// 2.4): its list of cycles may leave some out, and the factory's MCP server
/// says `stale` of it too. A page with no status is an error: it says nothing
/// of the factory.
pub fn status_of_health(page: &Value, now: i64) -> Result<Value, String> {
    let state = page["status"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("health: the page has no status")?;
    let checks = &page["checks"];
    let cycles_unread = checks.get("unknown").is_some_and(|unread| {
        // Of another form, it does not say what was read.
        unread
            .as_array()
            .is_none_or(|fields| fields.iter().any(|f| f.as_str() == Some("cycles")))
    });
    let is_old = page["time"]
        .as_str()
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .is_none_or(|t| now - t.timestamp() > HEALTH_STALE_SECONDS);
    let pause = &checks["pause"];
    let paused = checks["queue"]["paused"].as_bool() == Some(true)
        || !pause["flag"].is_null()
        || pause["label"].as_bool() == Some(true)
        || pause["lifted"].as_bool() == Some(true);
    let mut answer = serde_json::json!({
        "status": state,
        "output": page["output"],
        "stale": is_old || cycles_unread,
        "paused": paused,
        "limit": checks["limit"],
        "queue": checks["queue"],
        "demand": checks["demand"],
    });
    // Cycles the page leaves out stay left out, which reads as none; any
    // value it gives, null among them, must read as a list.
    if let Some(cycles) = checks.get("cycles") {
        answer["cycles"] = cycles.clone();
    }
    Ok(answer)
}

/// A page of `factory_events`, oldest first, with each event kept as the
/// server gave it, for a reader that passes the events on. A list left out
/// or not a list is no events: the live watch shows events as they come,
/// and one damaged page is no events on it. The page's cursor comes from
/// `next` alone when it is there (see [`Events::cursor`]), so a damaged
/// list never moves the watch past events by the list's own last cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Events {
    #[serde(default, deserialize_with = "events_as_given")]
    pub events: Vec<Value>,
    /// Where the next read starts: pass it as `after`.
    #[serde(default, deserialize_with = "readable")]
    pub(crate) next: Option<String>,
}

fn events_as_given<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Value>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    })
}

impl Events {
    pub fn read(answer: &Value) -> Result<Self, String> {
        serde_json::from_value(answer.clone())
            .map_err(|e| format!("factory_events: {}", bounded::quoted(&e.to_string())))
    }

    /// Where the next read starts: `next`, or else the last event's cursor.
    /// None when the page names neither.
    pub fn cursor(&self) -> Option<String> {
        self.next
            .clone()
            .or_else(|| self.events.last().and_then(|e| Event::of(e).cursor))
    }
}

/// What a reader of one `factory_events` event needs of it. Each field is
/// none when it is left out or does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Event {
    /// Where this event is in the log.
    #[serde(default, deserialize_with = "readable")]
    pub(crate) cursor: Option<String>,
    /// `start`, `skip`, `done` and so on.
    #[serde(default, deserialize_with = "readable")]
    pub kind: Option<String>,
    /// The dispatcher's line.
    #[serde(default, deserialize_with = "readable")]
    pub text: Option<String>,
}

impl Event {
    /// An event kept as the server gave it. One that is not an object has
    /// none of the fields.
    pub fn of(event: &Value) -> Self {
        serde_json::from_value(event.clone()).unwrap_or_default()
    }

    pub fn is_done(&self) -> bool {
        self.kind.as_deref() == Some("done")
    }
}

/// The repository `factory_status` names, read alone, so a damaged count
/// elsewhere in the answer does not hide it. None when it is left out or is
/// not a string.
pub(crate) fn status_repo(answer: &Value) -> Option<String> {
    #[derive(Deserialize)]
    struct Repo {
        #[serde(default, deserialize_with = "readable")]
        repo: Option<String>,
    }
    serde_json::from_value::<Repo>(answer.clone())
        .ok()
        .and_then(|r| r.repo)
}

/// Of `factory_status`, the keys a reader that shows a stranger the factory
/// may pass on. Copied by name, so a field tehas adds later stays out until
/// someone decides on it.
pub(crate) const OVERVIEW: [&str; 6] = ["paused", "planning", "queue", "stale", "hold", "repo"];

/// The [`OVERVIEW`] keys of a `factory_status` answer, each as given. A key
/// left out stays out, and an answer that is not an object gives none.
pub(crate) fn overview(answer: &Value) -> Map<String, Value> {
    OVERVIEW
        .into_iter()
        .filter_map(|k| answer.get(k).map(|v| (k.to_owned(), v.clone())))
        .collect()
}

/// A `factory_status` answer, read once for every reader of it: each typed
/// view as strict as its reader needs, taken when the answer is read, and the
/// parts a reader passes on as the server gave them (the overview's keys, the
/// lines of an issue's cycles and planning sessions, the answer whole). An
/// answer that is not an object does not read: it says nothing of the
/// factory to any reader.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusAnswer {
    status: Result<Status, String>,
    lines: Result<StatusLines, String>,
    repo: Option<String>,
    cycle_issues: Option<BTreeSet<u64>>,
    time: Option<String>,
    overview: Map<String, Value>,
    issue_lines: Vec<(u64, Value)>,
    whole: String,
}

impl StatusAnswer {
    /// The answer as a decision reads it, as [`Status`].
    pub fn status(&self) -> Result<Status, String> {
        self.status.clone()
    }

    /// The answer as a reader that prints it reads it, as [`StatusLines`].
    pub fn lines(&self) -> Result<StatusLines, String> {
        self.lines.clone()
    }

    /// The repository it names, read alone, so a damaged count elsewhere in
    /// the answer does not hide it.
    pub fn repo(&self) -> Option<String> {
        self.repo.clone()
    }

    /// The keys a stranger may be shown, each as given.
    pub fn overview(&self) -> Map<String, Value> {
        self.overview.clone()
    }

    /// The issues its cycles name, or none when it cannot say for every
    /// cycle, as [`cycle_issues`].
    pub fn cycle_issues(&self) -> Option<BTreeSet<u64>> {
        self.cycle_issues.clone()
    }

    /// When the health file it comes from was written, RFC 3339.
    pub fn time(&self) -> Option<&str> {
        self.time.as_deref()
    }

    /// The cycles, then the planning sessions, that name issue `n`, each as
    /// the server gave it, for a reader that shows the factory's own line.
    pub fn issue_lines(&self, n: u64) -> impl Iterator<Item = &Value> {
        self.issue_lines
            .iter()
            .filter(move |(i, _)| *i == n)
            .map(|(_, line)| line)
    }
}

impl<'de> Deserialize<'de> for StatusAnswer {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let answer = &Value::deserialize(d)?;
        if !answer.is_object() {
            return Err(serde::de::Error::custom("the answer is not an object"));
        }
        let of_issue = |s: &Value| Some((s.as_object()?.get("issue")?.as_u64()?, s.clone()));
        let issue_lines = ["cycles", "planning"]
            .into_iter()
            .flat_map(|k| answer[k].as_array().into_iter().flatten())
            .filter_map(of_issue)
            .collect();
        Ok(StatusAnswer {
            status: Status::read(answer),
            lines: StatusLines::read(answer),
            repo: status_repo(answer),
            cycle_issues: cycle_issues(answer),
            time: answer["time"].as_str().map(str::to_owned),
            overview: overview(answer),
            issue_lines,
            whole: answer.to_string(),
        })
    }
}

/// The answer whole, as JSON on one line.
impl std::fmt::Display for StatusAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.whole)
    }
}

/// `factory_session`: one run in full.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SessionAnswer {
    /// An answer without a session object does not read.
    pub session: SessionDetail,
}

/// The `session` of `factory_session`, as far as industry reads it. Each
/// field is none, and each list empty, when it is left out or does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDetail {
    #[serde(default, deserialize_with = "readable")]
    pub attempt: Option<u64>,
    /// Who or what started it.
    #[serde(default, deserialize_with = "readable")]
    pub how: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub outcome: Option<String>,
    /// How long it ran.
    #[serde(default, deserialize_with = "readable")]
    pub seconds: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub failed_step: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub failure_kind: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub park_reason: Option<String>,
    /// The tehas release that ran it.
    #[serde(default, deserialize_with = "readable")]
    pub tehas_version: Option<String>,
    /// The run's own tool calls, when tehas counts them for the run.
    #[serde(default, deserialize_with = "readable")]
    pub tool_calls: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub tool_errors: Option<u64>,
    /// An item that is not an object reads with none of its fields.
    #[serde(default, deserialize_with = "items_or_default")]
    pub steps: Vec<SessionStep>,
    #[serde(default, deserialize_with = "items_or_default")]
    pub roles: Vec<SessionRole>,
    #[serde(default, deserialize_with = "items_or_default")]
    pub logs: Vec<SessionLog>,
    /// How many logs the run left that are not in `logs`: which ones is not said.
    #[serde(default, deserialize_with = "readable")]
    pub logs_left_out: Option<u64>,
}

impl SessionDetail {
    /// Whether the run still has the log `file`.
    pub fn has_log(&self, file: &str) -> bool {
        self.logs.iter().any(|l| l.file.as_deref() == Some(file))
    }
}

/// One of `factory_session` `steps`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct SessionStep {
    #[serde(default, deserialize_with = "readable")]
    pub step: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub round: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub seconds: Option<u64>,
}

/// One of `factory_session` `roles`: an agent's share of the run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRole {
    #[serde(default, deserialize_with = "readable")]
    pub role: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "readable")]
    pub turns: Option<u64>,
    /// Input tokens.
    #[serde(default, deserialize_with = "readable")]
    pub input: Option<u64>,
    /// Output tokens.
    #[serde(default, deserialize_with = "readable")]
    pub output: Option<u64>,
    /// Model time, in milliseconds.
    #[serde(default, deserialize_with = "readable")]
    pub ms: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub tool_calls: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub tool_errors: Option<u64>,
}

/// One of `factory_session` `logs`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct SessionLog {
    /// The log's word, as `console`.
    #[serde(default, deserialize_with = "readable")]
    pub file: Option<String>,
}

/// The items of a list, each read as `T` or as `T`'s default when it does
/// not read; a list that is not one is empty.
fn items_or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<Vec<T>, D::Error> {
    items_or_none(d).map(Option::unwrap_or_default)
}

/// The same, or none when the field is left out or is not a list.
fn items_or_none<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    d: D,
) -> Result<Option<Vec<T>>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(items)) => Some(
            items
                .into_iter()
                .map(|v| serde_json::from_value(v).unwrap_or_default())
                .collect(),
        ),
        _ => None,
    })
}

/// A chunk of `factory_log`: masked text of a run's log. Each field is none
/// when it is left out or does not read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct LogChunk {
    /// The size of the whole masked log, in bytes. A read that does not get
    /// to the log's end may leave it out.
    #[serde(default, deserialize_with = "readable")]
    pub size: Option<u64>,
    /// Where the chunk starts.
    #[serde(default, deserialize_with = "readable")]
    pub offset: Option<u64>,
    /// Where the rest starts; none at the log's end.
    #[serde(default, deserialize_with = "readable")]
    pub next: Option<u64>,
    #[serde(default, deserialize_with = "readable")]
    pub text: Option<String>,
}
