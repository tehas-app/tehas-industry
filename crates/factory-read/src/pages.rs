//! The answers of the routes with what `factory-api`'s types leave out, and
//! the shapes an answer must have first. Those types take a field that is
//! missing or damaged for nothing in many places, as the readers of the MCP
//! server need it. Here each field a decision rests on is there and of its
//! kind, or the answer does not read.

use chrono::{DateTime, Utc};
use factory_api::mcp::{
    Events, LogChunk, Queue, SessionDetail, StatusAnswer, StatusCycle, StatusLimit,
};
use serde::Deserialize;

use crate::shape::{self, Filled, Object};
use crate::time;

/// `/v1/status`. A fact the factory left out is none, which says that it
/// is not known: never that nothing runs, that the answer is fresh or that a
/// start is free.
#[derive(Clone, Debug, PartialEq)]
pub struct FactoryStatus {
    /// `pass`, `warn` or `fail`.
    pub health: Option<String>,
    /// When the dispatcher last reported.
    pub time: Option<DateTime<Utc>>,
    /// Whether the counts and the cycles can be more than ten minutes old.
    /// See [`FactoryStatus::is_fresh`].
    pub stale: bool,
    pub paused: Option<bool>,
    pub limit: Option<StatusLimit>,
    pub repo: Option<String>,
    /// How many issues are being planned.
    pub planning: Option<u64>,
    /// The cycles, an empty list when none runs.
    pub cycles: Option<Vec<StatusCycle>>,
    /// The queue's counts.
    pub queue: Option<Queue>,
    pub(crate) answer: StatusAnswer,
}

impl FactoryStatus {
    /// Whether a cycle builds. None when the answer names none and leaves
    /// out a fact: it is never idle then.
    pub fn building(&self) -> Option<bool> {
        let runs = |c: &StatusCycle| c.running == Some(true);
        let counted = self.queue.as_ref().map(|q| q.building != Some(0));
        let named = self.cycles.as_ref().map(|c| c.iter().any(runs));
        match (counted, named) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            _ => self.answer().map(|_| false),
        }
    }

    /// Whether the counts and the cycles are at most ten minutes old. An
    /// answer without its time is not.
    pub fn is_fresh(&self) -> bool {
        !self.stale && self.time.is_some()
    }

    /// Whether nothing here speaks against a start: the answer is fresh and
    /// whole, the factory is not paused and its limit lets a cycle start.
    pub fn may_start(&self) -> bool {
        let limit_lets = self.limit.as_ref().is_some_and(|l| !l.stops());
        self.is_fresh() && self.answer().is_some() && self.paused == Some(false) && limit_lets
    }

    /// The answer as the readers of `factory_status` take it. None when it
    /// leaves out a fact those readers take for something: no cycles and no
    /// queue for nothing to do, no pause and no limit for a free start.
    pub fn answer(&self) -> Option<&StatusAnswer> {
        let known = self.health.is_some()
            && self.time.is_some()
            && self.paused.is_some()
            && self.limit.is_some()
            && self.cycles.is_some()
            && self.queue.is_some();
        known.then_some(&self.answer)
    }
}

/// `/v1/events`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventsPage {
    /// The events and the marker of the next read, which is always there.
    pub events: Events,
    /// Whether more can be read at once.
    pub more: bool,
    /// The logs that were begun anew: events of theirs since the last
    /// answer may be missing.
    pub gaps: Vec<String>,
}

/// `/v1/runs`, its runs read as `T`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunsPage<T> {
    pub runs: T,
    /// Whether the list is more than ten minutes old.
    pub stale: bool,
    /// How many runs the factory left out of this page as damaged, newer
    /// ones than those listed among them.
    pub left_out: u64,
}

/// `/v1/runs/{id}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFound {
    /// The run's own id, to hold against the one that was asked for.
    pub id: String,
    pub run: SessionDetail,
    /// Whether what is said of it is more than ten minutes old.
    pub stale: bool,
}

/// `/v1/runs/{id}/logs/{file}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPart {
    /// The run the log is of, to hold against the one that was asked for.
    pub id: String,
    /// Which log it is, to hold the same way.
    pub file: String,
    /// The part, with its size and its offset.
    pub part: LogChunk,
}

/// What a status must have, and what is not known when it is left out.
#[derive(Deserialize)]
pub(crate) struct StatusShape {
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) status: Option<Filled>,
    #[serde(default, deserialize_with = "time::perhaps")]
    pub(crate) time: Option<DateTime<Utc>>,
    pub(crate) stale: bool,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) paused: Option<bool>,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) limit: Option<Object<LimitShape>>,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) repo: Option<String>,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) planning: Option<u64>,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) cycles: Option<Vec<Object<CycleShape>>>,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) queue: Option<Object<QueueShape>>,
    #[serde(rename = "demand", default, deserialize_with = "shape::given")]
    _demand: Option<Object<DemandShape>>,
}

#[derive(Deserialize)]
pub(crate) struct LimitShape {
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) state: Option<Filled>,
}

#[derive(Deserialize)]
pub(crate) struct CycleShape {
    #[serde(rename = "issue")]
    _issue: u64,
    #[serde(rename = "running")]
    _running: bool,
}

#[derive(Deserialize)]
pub(crate) struct QueueShape {
    #[serde(rename = "inLine")]
    _in_line: u64,
    #[serde(rename = "building")]
    _building: u64,
}

#[derive(Deserialize)]
struct DemandShape {
    #[serde(rename = "waiting", default, deserialize_with = "shape::given")]
    _waiting: Option<u64>,
}

/// What a page of events must have. Its marker is what the reader goes on
/// from, past every event before it.
#[derive(Deserialize)]
pub(crate) struct EventsShape {
    #[serde(rename = "events")]
    _events: Vec<Object<EventShape>>,
    #[serde(rename = "next")]
    _next: Filled,
    pub(crate) more: bool,
    #[serde(default)]
    pub(crate) gaps: Vec<String>,
}

#[derive(Deserialize)]
struct EventShape {
    #[serde(rename = "kind")]
    _kind: Filled,
}

/// What the decisions must have: the newest of each issue is chosen by its
/// time.
#[derive(Deserialize)]
pub(crate) struct DecisionsShape {
    #[serde(rename = "decisions")]
    _decisions: Vec<Object<DecisionShape>>,
    #[serde(rename = "whole")]
    _whole: bool,
}

#[derive(Deserialize)]
struct DecisionShape {
    #[serde(rename = "time", deserialize_with = "time::needed")]
    _time: DateTime<Utc>,
    #[serde(rename = "decision")]
    _decision: Filled,
    #[serde(rename = "issue")]
    _issue: u64,
}

/// What a page of runs must have.
#[derive(Deserialize)]
pub(crate) struct RunsShape {
    #[serde(rename = "runs")]
    _runs: Vec<Object<RunShape>>,
    /// Missing is the end of the list, so a damaged one is an error.
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) next: Option<Filled>,
    pub(crate) stale: bool,
    #[serde(rename = "leftOut", default)]
    pub(crate) left_out: u64,
}

#[derive(Deserialize)]
struct RunShape {
    #[serde(rename = "id")]
    _id: Filled,
    #[serde(rename = "kind")]
    _kind: Filled,
    #[serde(rename = "issue")]
    _issue: u64,
    #[serde(rename = "ended", default, deserialize_with = "time::perhaps")]
    _ended: Option<DateTime<Utc>>,
    #[serde(rename = "outcome", default, deserialize_with = "shape::given")]
    _outcome: Option<Filled>,
    #[serde(rename = "failedStep", default, deserialize_with = "shape::given")]
    _failed_step: Option<Filled>,
}

/// What one run's answer must have.
#[derive(Deserialize)]
pub(crate) struct FoundShape {
    pub(crate) run: Object<DetailShape>,
    pub(crate) stale: bool,
}

#[derive(Deserialize)]
pub(crate) struct DetailShape {
    pub(crate) id: Filled,
    #[serde(rename = "outcome", default, deserialize_with = "shape::given")]
    _outcome: Option<Filled>,
    #[serde(rename = "failedStep", default, deserialize_with = "shape::given")]
    _failed_step: Option<Filled>,
    /// Left out, it would pass for a run without a log.
    #[serde(rename = "logs")]
    _logs: Vec<Object<RunLogShape>>,
    #[serde(rename = "steps", default)]
    _steps: Vec<Object<AnyShape>>,
    #[serde(rename = "roles", default)]
    _roles: Vec<Object<AnyShape>>,
}

#[derive(Deserialize)]
struct RunLogShape {
    #[serde(rename = "file")]
    _file: Filled,
}

/// An object whose fields are shown to a person alone.
#[derive(Deserialize)]
struct AnyShape {}

/// What a log's part must have. A reader goes on by these numbers.
#[derive(Deserialize)]
pub(crate) struct LogShape {
    pub(crate) id: Filled,
    pub(crate) file: Filled,
    pub(crate) size: u64,
    pub(crate) offset: u64,
    #[serde(default, deserialize_with = "shape::given")]
    pub(crate) next: Option<u64>,
    pub(crate) text: String,
}
