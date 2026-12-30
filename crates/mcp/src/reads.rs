//! The factory's reads by name (tehas `host/docs/mcp-server.md`, "Tools"):
//! each asks one tool with the arguments it takes and reads the answer into
//! the type of `factory_api::mcp` that owns its shape. A caller names what
//! it wants to know; the tools' names and arguments are written here.

use factory_api::mcp::{
    Decisions, Events, LogChunk, SessionAnswer, SessionDetail, SessionLines, Sessions, StatusAnswer,
};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{Client, McpError};

/// A tool of the factory's MCP server this crate knows by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactoryTool {
    Status,
    Sessions,
    Session,
    Log,
    Events,
    Decisions,
    Park,
    Issues,
    Endings,
    Stats,
}

impl FactoryTool {
    /// Its name on the server.
    pub const fn name(self) -> &'static str {
        match self {
            FactoryTool::Status => "factory_status",
            FactoryTool::Sessions => "factory_sessions",
            FactoryTool::Session => "factory_session",
            FactoryTool::Log => "factory_log",
            FactoryTool::Events => "factory_events",
            FactoryTool::Decisions => "factory_decisions",
            FactoryTool::Park => "factory_park",
            FactoryTool::Issues => "factory_issues",
            FactoryTool::Endings => "factory_endings",
            FactoryTool::Stats => "factory_stats",
        }
    }
}

/// Which runs a page of `factory_sessions` asks for. Left as none, a filter
/// is not sent and the server's default holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionsAsk {
    pub issue: Option<u64>,
    /// Only work runs, not planning turns.
    pub work_only: bool,
    /// Only runs that ended this way, as `parked`.
    pub outcome: Option<String>,
    /// The most runs on the page.
    pub limit: Option<u32>,
    /// The `next` of the page before.
    pub before: Option<String>,
}

impl SessionsAsk {
    fn args(&self) -> Value {
        let mut a = Map::new();
        if let Some(n) = self.issue {
            a.insert("issue".into(), json!(n));
        }
        if self.work_only {
            a.insert("kind".into(), json!("work"));
        }
        if let Some(o) = &self.outcome {
            a.insert("outcome".into(), json!(o));
        }
        if let Some(n) = self.limit {
            a.insert("limit".into(), json!(n));
        }
        if let Some(b) = &self.before {
            a.insert("before".into(), json!(b));
        }
        Value::Object(a)
    }
}

impl Client {
    /// `factory_status`. An answer that is not an object does not read: it
    /// says nothing of the factory to any of the readers.
    pub async fn status(&self) -> Result<StatusAnswer, McpError> {
        self.read(FactoryTool::Status, json!({})).await
    }

    /// A page of `factory_sessions`, newest first.
    pub async fn sessions(&self, ask: &SessionsAsk) -> Result<Sessions, McpError> {
        self.sessions_as(ask).await
    }

    /// The same, read as the caller's own `T`.
    pub async fn sessions_as<T: DeserializeOwned>(&self, ask: &SessionsAsk) -> Result<T, McpError> {
        self.read(FactoryTool::Sessions, ask.args()).await
    }

    /// A page of `factory_sessions` with each run kept as the server gave it.
    pub async fn session_lines(&self, ask: &SessionsAsk) -> Result<SessionLines, McpError> {
        self.sessions_as(ask).await
    }

    /// `factory_session` of the run `id`. An answer without its session
    /// does not read.
    pub async fn session(&self, id: &str) -> Result<SessionDetail, McpError> {
        let a: SessionAnswer = self.session_as(id).await?;
        Ok(a.session)
    }

    /// The answer of `factory_session`, read as the caller's own `T`.
    pub async fn session_as<T: DeserializeOwned>(&self, id: &str) -> Result<T, McpError> {
        self.read(FactoryTool::Session, json!({"id": id})).await
    }

    /// `factory_log`: `bytes` of the run `id`'s log `file`, from `offset`,
    /// or from the start when none.
    pub async fn log(
        &self,
        id: &str,
        file: &str,
        offset: Option<u64>,
        bytes: usize,
    ) -> Result<LogChunk, McpError> {
        self.log_as(id, file, offset, bytes).await
    }

    /// The same, read as the caller's own `T`.
    pub async fn log_as<T: DeserializeOwned>(
        &self,
        id: &str,
        file: &str,
        offset: Option<u64>,
        bytes: usize,
    ) -> Result<T, McpError> {
        let mut args = json!({"id": id, "file": file, "bytes": bytes});
        if let Some(o) = offset {
            args["offset"] = json!(o);
        }
        self.read(FactoryTool::Log, args).await
    }

    /// The size in bytes of the run `id`'s whole masked log `file`. Asked of
    /// `factory_log` as the whole log gzipped, the one read that always gives
    /// it. The log comes with the answer and is not kept, and one at a time
    /// is asked for, so a client never holds two.
    pub async fn log_size(&self, id: &str, file: &str) -> Result<u64, McpError> {
        let _one = self.whole_log.lock().await;
        let args = json!({"id": id, "file": file, "gzip": true});
        let whole: LogChunk = self.read(FactoryTool::Log, args).await?;
        whole.size.ok_or_else(|| {
            McpError::Unreadable(format!(
                "{}: the gzipped log has no size",
                FactoryTool::Log.name()
            ))
        })
    }

    /// A page of `factory_events` after the cursor `after`, or the newest
    /// when none.
    pub async fn events(&self, after: Option<&str>) -> Result<Events, McpError> {
        self.events_as(after).await
    }

    /// The same, read as the caller's own `T`.
    pub async fn events_as<T: DeserializeOwned>(&self, after: Option<&str>) -> Result<T, McpError> {
        let args = match after {
            Some(c) => json!({"after": c}),
            None => json!({}),
        };
        self.read(FactoryTool::Events, args).await
    }

    /// The dispatcher's last `limit` decisions, `factory_decisions`.
    pub async fn decisions(&self, limit: u32) -> Result<Decisions, McpError> {
        self.read(FactoryTool::Decisions, json!({"limit": limit}))
            .await
    }

    /// `factory_decisions` as the server gave it, one line of JSON, for a
    /// reader that prints it whole (`industry-mcp decisions`).
    pub async fn decisions_text(&self, limit: u32) -> Result<String, McpError> {
        let tool = FactoryTool::Decisions;
        let answer = self.call(tool.name(), json!({"limit": limit})).await?;
        Ok(answer.to_string())
    }

    /// `factory_park` of issue `n`: why its last run stopped, as the server
    /// gave it, one line of JSON. Industry reads nothing of it; a reader
    /// prints it (`industry-mcp park-evidence`).
    pub async fn park_text(&self, n: u64) -> Result<String, McpError> {
        let tool = FactoryTool::Park;
        Ok(self
            .call(tool.name(), json!({"issue": n}))
            .await?
            .to_string())
    }

    async fn read<T: DeserializeOwned>(
        &self,
        tool: FactoryTool,
        args: Value,
    ) -> Result<T, McpError> {
        let answer = self.call(tool.name(), args).await?;
        serde_json::from_value(answer)
            // The reason has parts of the answer in it, which a factory wrote.
            .map_err(|e| {
                let why = crate::quoted(&e.to_string());
                McpError::Unreadable(format!("{}: {why}", tool.name()))
            })
    }
}
