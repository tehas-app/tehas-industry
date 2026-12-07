//! pi's RPC wire (`pi --mode rpc`): what goes to its stdin, what comes back
//! on its stdout, and how one turn becomes chat lines.
//!
//! The record names are pi's own (its `docs/rpc.md`, `docs/json.md` and
//! `docs/rpc-extension-ui.md`), and the jobs status is pi-rukas's
//! ("Headless clients" in its README).

use crate::line::{Kind, Line};
use std::path::{Component, Path};

use serde_json::{Value, json};

/// pi-rukas reports the subagent reports it still owes under this key.
const JOBS_KEY: &str = "pi-rukas-jobs";

/// A message to pi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToPi {
    /// Starts a run, when none is running.
    Prompt(String),
    /// Joins the running one, after its current tool calls.
    Steer(String),
}

impl ToPi {
    /// One JSON record, without the trailing LF. serde_json escapes every
    /// control character, so the record cannot span two lines.
    pub fn wire(&self) -> String {
        let (kind, message) = match self {
            ToPi::Prompt(m) => ("prompt", m),
            ToPi::Steer(m) => ("steer", m),
        };
        json!({ "type": kind, "message": message }).to_string()
    }
}

/// What a record from pi means to the chat. Everything else is `Other`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromPi {
    /// A piece of the reply text.
    Text(String),
    /// A tool started; its arguments as JSON.
    ToolStart(String),
    /// The model began a new message. A retry after a provider error, or an
    /// answer to a steer, comes as a new message in the same run.
    MessageStart,
    /// pi will not continue on its own.
    TurnEnd,
    /// Subagent reports pi-rukas still owes.
    Jobs(u32),
    /// The steers pi holds that no step has read yet, as pi has them.
    Steering(Vec<String>),
    /// The size of the context, in tokens, as of the model's last reply.
    Context(u64),
    Other,
}

pub fn parse(line: &str) -> FromPi {
    let Ok(record) = serde_json::from_str::<Value>(line) else {
        return FromPi::Other;
    };
    match record["type"].as_str() {
        Some("message_update") => {
            let update = &record["assistantMessageEvent"];
            match (update["type"].as_str(), update["delta"].as_str()) {
                // Thinking and tool-call deltas are not the reply.
                (Some("text_delta"), Some(delta)) => FromPi::Text(delta.to_string()),
                _ => FromPi::Other,
            }
        }
        Some("message_start") if record["message"]["role"] == "assistant" => FromPi::MessageStart,
        Some("message_end") if record["message"]["role"] == "assistant" => {
            reading(&record["message"]).map_or(FromPi::Other, FromPi::Context)
        }
        Some("tool_execution_start") => FromPi::ToolStart(record["args"].to_string()),
        // Not agent_end: retries, compaction and steering can follow it.
        Some("agent_settled") => FromPi::TurnEnd,
        // The whole queue each time, so the latest one is what is left.
        Some("queue_update") => FromPi::Steering(
            record["steering"]
                .as_array()
                .map(|a| {
                    // Anything not text still counts as held.
                    a.iter()
                        .map(|m| m.as_str().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap_or_default(),
        ),
        Some("extension_ui_request")
            if record["method"] == "setStatus" && record["statusKey"] == JOBS_KEY =>
        {
            match &record["statusText"] {
                // A cleared status is the count before any update: none.
                Value::Null => FromPi::Jobs(0),
                Value::String(s) => s.parse().map_or(FromPi::Other, FromPi::Jobs),
                _ => FromPi::Other,
            }
        }
        _ => FromPi::Other,
    }
}

/// A record of what pi has so far, which the record at the end holds whole:
/// a `message_update` or a `tool_execution_update`.
pub fn streaming(line: &str) -> bool {
    let Ok(record) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    matches!(
        record["type"].as_str(),
        Some("message_update" | "tool_execution_update")
    )
}

/// The command a [`Response`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Prompt,
    Steer,
    /// Any command the session does not send.
    Other,
}

/// pi's answer to a command it was sent: its `response` record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Response {
    pub command: Command,
    /// Its `success`, when it says one.
    pub success: Option<bool>,
    /// An extension took the prompt: its `data.disposition` is `handled`.
    pub handled: bool,
}

impl Response {
    /// pi took a prompt or a steer: its preflight passed, or it queued the
    /// steer.
    pub fn took(&self) -> bool {
        matches!(self.command, Command::Prompt | Command::Steer) && self.success == Some(true)
    }

    /// pi answered a prompt with a failure: no run started for it.
    pub fn refused(&self) -> bool {
        self.command == Command::Prompt && self.success == Some(false)
    }

    /// pi's answer to a steer, whether it queued it or not.
    pub fn answers_steer(&self) -> bool {
        self.command == Command::Steer
    }

    /// pi answered a steer with a failure: it did not queue it.
    pub fn steer_refused(&self) -> bool {
        self.command == Command::Steer && self.success == Some(false)
    }

    /// An extension took the prompt: no run started for it.
    pub fn handled_prompt(&self) -> bool {
        self.command == Command::Prompt && self.success == Some(true) && self.handled
    }
}

/// `line` as pi's answer to a command, or `None` when it is no `response`.
pub fn response(line: &str) -> Option<Response> {
    let record = serde_json::from_str::<Value>(line).ok()?;
    if record["type"] != "response" {
        return None;
    }
    let command = match record["command"].as_str() {
        Some("prompt") => Command::Prompt,
        Some("steer") => Command::Steer,
        _ => Command::Other,
    };
    Some(Response {
        command,
        success: record["success"].as_bool(),
        handled: record["data"]["disposition"] == "handled",
    })
}

/// The size of the context by pi's own rule: the total, else the sum of the
/// parts. pi 1.3.0 reports a total of zero on a failed reply and from a server
/// that sends no usage, so those leave the last reading standing.
fn reading(message: &Value) -> Option<u64> {
    if matches!(message["stopReason"].as_str(), Some("error" | "aborted")) {
        return None;
    }
    let usage = &message["usage"];
    let total = usage["totalTokens"].as_u64().unwrap_or(0);
    let total = if total > 0 {
        total
    } else {
        ["input", "output", "cacheRead", "cacheWrite"]
            .iter()
            .map(|k| usage[*k].as_u64().unwrap_or(0))
            .sum()
    };
    (total > 0).then_some(total)
}

/// The whole reply of a turn that has nothing to say (`system.md`). A model
/// told to say nothing still wrote "no action", so silence has its own word.
pub const QUIET: &str = "NOTHING_NEW";

/// The reply says nothing, whatever a model dressed the word in.
pub fn is_quiet(reply: &str) -> bool {
    reply.trim_matches(|c: char| c == '`' || c == '.') == QUIET
}

/// One turn's records, collected.
#[derive(Debug, Default)]
pub struct Turn {
    /// The reply text, split where a tool started or a new message began:
    /// text before a tool call is the model narrating its work, and text of
    /// an earlier message is a failed attempt or a reply already overtaken.
    segments: Vec<String>,
    /// Set once a tool starts: the issue the turn's tools first named.
    working: Option<Option<u64>>,
}

impl Turn {
    pub fn push(&mut self, e: FromPi) {
        match e {
            FromPi::Text(t) => match self.segments.last_mut() {
                Some(s) => s.push_str(&t),
                None => self.segments.push(t),
            },
            FromPi::MessageStart => self.segments.push(String::new()),
            FromPi::ToolStart(args) => {
                self.segments.push(String::new());
                if !matches!(self.working, Some(Some(_))) {
                    self.working = Some(issue_in(&args));
                }
            }
            FromPi::TurnEnd
            | FromPi::Jobs(_)
            | FromPi::Steering(_)
            | FromPi::Context(_)
            | FromPi::Other => {}
        }
    }

    /// The last thing said, which is the answer. When the turn ends on a tool
    /// call, what was said before it is all there is. `QUIET` comes back as
    /// it stands, so a caller can tell it from no text.
    pub fn reply(&self) -> Option<&str> {
        self.segments
            .iter()
            .rev()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
    }

    pub fn lines(&self, at: i64) -> Vec<Line> {
        let mut lines = Vec::new();
        if let Some(named) = self.working {
            let text = match named {
                Some(n) => format!("Reading #{n}"),
                None => "Working".to_string(),
            };
            lines.push(Line {
                kind: Kind::Working,
                text,
                links: Vec::new(),
                at,
                from: None,
            });
        }
        if let Some(reply) = self.reply().filter(|r| !is_quiet(r)) {
            let asks = reply.ends_with('?') || reply.to_lowercase().contains("needs you");
            let (kind, links) = if asks {
                (Kind::Question, github_links(reply))
            } else {
                (Kind::Millwright, Vec::new())
            };
            lines.push(Line {
                kind,
                text: reply.to_string(),
                links,
                at,
                from: None,
            });
        }
        lines
    }
}

/// The issue a tool call is about: the first `#N`, else the first
/// `/issues/N` or `/pull/N`, else the first bare number that is not a
/// flag's value (`scripts/factory history 943`, but not `-n 20`).
fn issue_in(args: &str) -> Option<u64> {
    let text = match serde_json::from_str::<Value>(args) {
        Ok(v) => {
            let mut out = String::new();
            strings_of(&v, &mut out);
            out
        }
        Err(_) => args.to_string(),
    };
    after_marker(&text, "#")
        .or_else(|| after_marker(&text, "/issues/"))
        .or_else(|| after_marker(&text, "/pull/"))
        .or_else(|| bare_number(&text))
}

fn strings_of(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => {
            out.push_str(s);
            out.push(' ');
        }
        Value::Array(a) => a.iter().for_each(|x| strings_of(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings_of(x, out)),
        _ => {}
    }
}

fn after_marker(text: &str, marker: &str) -> Option<u64> {
    text.match_indices(marker).find_map(|(i, _)| {
        let digits: String = text[i + marker.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    })
}

fn bare_number(text: &str) -> Option<u64> {
    let mut previous = "";
    for token in text.split_whitespace() {
        let word = token.trim_matches(|c| c == '\'' || c == '"');
        if !previous.starts_with('-')
            && !word.is_empty()
            && word.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = word.parse()
        {
            return Some(n);
        }
        previous = token;
    }
    None
}

/// Every GitHub issue or pull request URL in the text, in order, once each.
fn github_links(text: &str) -> Vec<String> {
    const BASE: &str = "https://github.com/";
    let name_ok = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let mut links: Vec<String> = Vec::new();
    for (start, _) in text.match_indices(BASE) {
        let mut parts = text[start + BASE.len()..].splitn(4, '/');
        let (Some(owner), Some(repo), Some(kind), Some(tail)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        if !name_ok(owner)
            || !name_ok(repo)
            || !matches!(kind, "issues" | "pull")
            || digits.is_empty()
        {
            continue;
        }
        let link = format!("{BASE}{owner}/{repo}/{kind}/{digits}");
        if !links.contains(&link) {
            links.push(link);
        }
    }
    links
}

/// The path under `skills` that this record of pi's stream reads, if it is a
/// read of a skill's file. Only pi's read tool counts: a shell command can
/// name a path without reading it, and these counts retire lessons.
pub fn skill_read(raw: &str, skills: &Path) -> Option<String> {
    if !raw.contains("tool_execution_start") {
        return None;
    }
    let record: Value = serde_json::from_str(raw).ok()?;
    if record["type"] != "tool_execution_start" || record["toolName"] != "read" {
        return None;
    }
    let args = &record["args"];
    let path = Path::new(args["path"].as_str().or(args["file_path"].as_str())?);
    if path.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let inside = path.strip_prefix(skills).ok()?.to_str()?;
    (!inside.is_empty()).then(|| inside.to_string())
}

/// A tool call this record of pi's stream starts: its id, and the start of
/// what it was asked, at most `HEAD_MAX` characters. A shell command's head
/// is its first line, with a leading `cd <dir> &&` left out, a read's its
/// path, anything else its arguments. The session runs the skill's scripts
/// from the skill's folder, so with the `cd` every head of a shift read the
/// same and named nothing (#302).
pub fn tool_call(raw: &str) -> Option<(String, String)> {
    if !raw.contains("tool_execution_start") {
        return None;
    }
    let record: Value = serde_json::from_str(raw).ok()?;
    if record["type"] != "tool_execution_start" {
        return None;
    }
    let id = record["toolCallId"].as_str()?.to_string();
    let args = &record["args"];
    let head = match (args["command"].as_str(), args["path"].as_str()) {
        (Some(c), _) => without_cd(c.lines().next().unwrap_or_default()).to_string(),
        (None, Some(p)) => p.to_string(),
        (None, None) => args.to_string(),
    };
    let head = match head.char_indices().nth(crate::shift::HEAD_MAX) {
        Some((at, _)) => head[..at].to_string(),
        None => head,
    };
    Some((id, head))
}

/// `line` with each leading `cd <dir> &&` or `cd <dir>;` taken off, as long
/// as something is left after it.
fn without_cd(line: &str) -> &str {
    let mut rest = line;
    loop {
        let Some(dir) = rest.trim_start().strip_prefix("cd ") else {
            return rest;
        };
        let dir = dir.trim_start();
        let end = dir
            .find(|c: char| c.is_whitespace() || c == ';')
            .unwrap_or(dir.len());
        let tail = dir[end..].trim_start();
        let next = tail.strip_prefix("&&").or_else(|| tail.strip_prefix(';'));
        match next.map(str::trim_start) {
            Some(n) if end > 0 && !n.is_empty() => rest = n,
            _ => return rest,
        }
    }
}

/// How pi-rukas's merge guard begins the reason of a command it held: one it
/// could not read as a merge, so it refused it without running it. pi gives
/// the reason back as the call's error result.
pub const GUARD_HOLD: &str = "command held (not a merge)";

/// Whether this record of pi's stream ends a tool call the merge guard held.
/// Only the hold counts: a merge the guard refused was read, and is not a
/// read the session lost.
pub fn guard_hold(raw: &str) -> bool {
    if !raw.contains("tool_execution_end") || !raw.contains(GUARD_HOLD) {
        return false;
    }
    let Ok(record) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    if record["type"] != "tool_execution_end" || record["isError"] == false {
        return false;
    }
    record["result"]["content"].as_array().is_some_and(|parts| {
        parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .any(|t| t.trim_start().starts_with(GUARD_HOLD))
    })
}

/// A tool call this record of pi's stream ends: its id, the tool's name, and
/// the bytes of text in its result, which is what reaches the context.
pub fn tool_result(raw: &str) -> Option<(String, String, u64)> {
    if !raw.contains("tool_execution_end") {
        return None;
    }
    let record: Value = serde_json::from_str(raw).ok()?;
    if record["type"] != "tool_execution_end" {
        return None;
    }
    let id = record["toolCallId"].as_str()?.to_string();
    let tool = record["toolName"].as_str().unwrap_or_default().to_string();
    let bytes = record["result"]["content"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .map(|t| t.len() as u64)
                .sum()
        })
        .unwrap_or(0);
    Some((id, tool, bytes))
}
