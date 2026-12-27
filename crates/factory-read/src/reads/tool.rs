//! The reads over MCP, by the client of today, in the types of the read
//! interface. What the tool leaves out is what its readers take it for today.

use std::fmt;

use chrono::DateTime;
use factory_api::mcp::{
    Decisions, Events, LogChunk, SessionDetail, SessionLines, Sessions, StatusAnswer,
};
use mcp::{Client, McpError, SessionsAsk, ToolArgs};
use redact::Secret;
use serde::Deserialize;
use serde_json::Value;

use super::ReadError;
use crate::answers::damaged;
use crate::pages::{EventsPage, FactoryStatus, Hold, LogPart, RunFound, RunsPage};
use crate::refusal::soft;

/// One factory's MCP server.
pub struct Tool(Client);

impl fmt::Debug for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// `factory_events` with what its type leaves out.
#[derive(Deserialize)]
struct ToolEvents {
    #[serde(flatten)]
    events: Events,
    #[serde(default, deserialize_with = "soft")]
    more: Option<bool>,
    #[serde(default, deserialize_with = "soft")]
    gaps: Option<Vec<String>>,
}

/// The same of `factory_sessions`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolRuns<T> {
    #[serde(flatten)]
    runs: T,
    #[serde(default, deserialize_with = "soft")]
    stale: Option<bool>,
    #[serde(default, deserialize_with = "soft")]
    left_out: Option<u64>,
}

impl<T> ToolRuns<T> {
    /// A list that does not say how old it is can be old.
    fn page(self) -> RunsPage<T> {
        RunsPage {
            runs: self.runs,
            stale: self.stale.unwrap_or(true),
            left_out: self.left_out.unwrap_or(0),
        }
    }
}

/// The same of `factory_session`.
#[derive(Deserialize)]
struct ToolRun {
    session: ToolDetail,
    #[serde(default, deserialize_with = "soft")]
    stale: Option<bool>,
}

#[derive(Deserialize)]
struct ToolDetail {
    #[serde(default, deserialize_with = "soft")]
    id: Option<String>,
    #[serde(flatten)]
    run: SessionDetail,
}

/// The same of `factory_log`.
#[derive(Deserialize)]
struct ToolLog {
    #[serde(default, deserialize_with = "soft")]
    id: Option<String>,
    #[serde(default, deserialize_with = "soft")]
    file: Option<String>,
    #[serde(flatten)]
    part: LogChunk,
}

/// What the answer says it is of, or what was asked for when it says nothing.
fn asked(said: Option<String>, asked: &str, what: &'static str) -> Result<String, ReadError> {
    match said {
        Some(said) if said != asked => Err(ReadError::NotAsked(what)),
        _ => Ok(asked.to_owned()),
    }
}

impl Tool {
    pub(super) fn new(url: &str, key: &Secret) -> Result<Tool, ReadError> {
        let client = Client::new(url, key.expose().to_owned());
        client.map(Tool).map_err(|e| McpError::Failed(e).into())
    }

    pub(super) async fn status(&self) -> Result<FactoryStatus, ReadError> {
        status(self.0.status().await?)
    }

    pub(super) async fn events(&self, after: Option<&str>) -> Result<EventsPage, ReadError> {
        let page: ToolEvents = self.0.events_as(after).await?;
        Ok(EventsPage {
            events: page.events,
            more: page.more.unwrap_or(false),
            gaps: page.gaps.unwrap_or_default(),
        })
    }

    pub(super) async fn decisions(&self, limit: u32) -> Result<Decisions, ReadError> {
        Ok(self.0.decisions(limit).await?)
    }

    pub(super) async fn decisions_line(&self, limit: u32) -> Result<String, ReadError> {
        Ok(self.0.decisions_text(limit).await?)
    }

    pub(super) async fn runs(&self, ask: &SessionsAsk) -> Result<RunsPage<Sessions>, ReadError> {
        let page: ToolRuns<Sessions> = self.0.sessions_as(ask).await?;
        Ok(page.page())
    }

    pub(super) async fn run_lines(
        &self,
        ask: &SessionsAsk,
    ) -> Result<RunsPage<SessionLines>, ReadError> {
        let page: ToolRuns<SessionLines> = self.0.sessions_as(ask).await?;
        Ok(page.page())
    }

    pub(super) async fn run(&self, id: &str) -> Result<RunFound, ReadError> {
        let found: ToolRun = self.0.session_as(id).await?;
        Ok(RunFound {
            id: asked(found.session.id, id, "run")?,
            run: found.session.run,
            stale: found.stale.unwrap_or(true),
        })
    }

    pub(super) async fn log(
        &self,
        id: &str,
        file: &str,
        offset: Option<u64>,
        bytes: usize,
    ) -> Result<LogPart, ReadError> {
        let got: ToolLog = self.0.log_as(id, file, offset, bytes).await?;
        Ok(LogPart {
            id: asked(got.id, id, "log")?,
            file: asked(got.file, file, "log")?,
            part: got.part,
        })
    }

    pub(super) async fn log_size(&self, id: &str, file: &str) -> Result<u64, ReadError> {
        Ok(self.0.log_size(id, file).await?)
    }

    pub(super) async fn stop_line(&self, issue: u64) -> Result<String, ReadError> {
        Ok(self.0.park_text(issue).await?)
    }

    pub(super) async fn health_page(&self) -> Result<Value, ReadError> {
        Ok(self.0.health_page().await?)
    }

    pub(super) async fn call(&self, tool: &str, args: &ToolArgs) -> Result<String, ReadError> {
        Ok(self.0.call_text(tool, args).await?)
    }
}

/// The tool's status in the interface's type.
fn status(answer: StatusAnswer) -> Result<FactoryStatus, ReadError> {
    let unread = |e: String| damaged("status", &e);
    let status = answer.status().map_err(unread)?;
    let lines = answer.lines().map_err(unread)?;
    let given = answer.overview();
    let planning = given.get("planning");
    let hold = given.get("hold").filter(|h| !h.is_null());
    Ok(FactoryStatus {
        health: status.health().ok().map(str::to_owned),
        time: answer
            .time()
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.to_utc()),
        stale: lines.stale.unwrap_or(true),
        paused: Some(status.is_paused()),
        // A hold that does not read holds all the same.
        hold: hold.map(|h| {
            Hold::deserialize(h).unwrap_or(Hold {
                why: None,
                text: None,
            })
        }),
        repo: answer.repo(),
        planning: planning.and_then(|p| p.as_u64().or_else(|| Some(p.as_array()?.len() as u64))),
        limit: Some(status.limit),
        cycles: Some(status.cycles),
        queue: Some(status.queue),
        answer: Some(answer),
    })
}
