//! The skill's adapter verbs, shaped from MCP answers into what its SSH path
//! prints, so the scripts above the adapter read one form either way.

use std::collections::BTreeMap;

use factory_api::mcp::{Session, StageIssue, Status};
use serde_json::Value;

/// The `factory status --sweep` lines (skills/millwright/scripts/factory)
/// from a `factory_status` answer, the issues of `factory_issues` for the
/// stage `stopped`, and the newest work run of each stopped issue where it
/// was read (`factory_sessions`). A stop whose newest run was a refused
/// start carries the word `refused`.
pub fn sweep(
    status: &Status,
    stopped: &[StageIssue],
    newest: &BTreeMap<u64, Session>,
) -> Result<Vec<String>, String> {
    let health = status.health()?;
    let stale = status.is_stale();
    let mut lines = vec![if stale {
        "health stale".to_owned()
    } else {
        match status.output.as_deref().map(str::trim) {
            Some(why) if !why.is_empty() => format!("health {health} {why}"),
            _ => format!("health {health}"),
        }
    }];
    let in_line = status.queue.in_line.unwrap_or(0);
    // The server does not say how many slots the factory has or how many
    // are free. Nothing starts while it is paused, stale or without a
    // limit it can use. With nothing building, a slot is free: inLine
    // counts issues the dispatcher holds (an open blocker, an open planning
    // session), so a held issue does not mean the slot was taken. With a
    // cycle building and issues in line, the line may be waiting for that
    // slot. Otherwise a slot may be free, and one is the most that is known.
    let blocked = stale || status.is_paused() || status.limit.stops();
    let free = u64::from(!blocked && (in_line == 0 || !status.building()));
    lines.push(format!("free {free}"));
    let waiting = status.demand.waiting.unwrap_or(0);
    lines.push(format!("waiting {waiting}"));
    lines.push(format!("queued {in_line}"));
    for issue in stopped {
        let n = issue.number;
        let at = issue.updated_at.as_deref().unwrap_or("-");
        if newest.get(&n).is_some_and(|run| run.refused_start(n)) {
            lines.push(format!("stopped {n} {at} refused"));
        } else {
            lines.push(format!("stopped {n} {at}"));
        }
    }
    Ok(lines)
}

/// The longest line `status_lines` prints, in characters.
pub const STATUS_LINE_MAX: usize = 200;
/// The most lines `status_lines` prints of one list (the health text, the
/// cycles, the planning sessions).
pub const STATUS_ITEMS_MAX: usize = 10;

/// `factory status` over MCP: a `factory_status` answer as short lines, so a
/// pass that reads it does not take the whole object into its context
/// (#302). `industry-mcp status --json` still prints the object whole.
///
/// ```text
/// health <state> [stale]
/// output <a line of the health text>      at most STATUS_ITEMS_MAX
/// paused yes|no
/// limit <key>=<value> ...
/// queue <key>=<value> ...                 a list counts as its length
/// cycle <issue> <status> <step> [since <time>]
/// planning <issue> [turn <n>]
/// demand <key>=<value> ...
/// platform <key>=<value> ...
/// repo <repo>
/// generated <time>
/// more <key> ...                          keys left to status --json
/// ```
///
/// A list longer than STATUS_ITEMS_MAX ends with `<word> ... <k> more`. An
/// answer with no status is an error, as in `sweep`.
pub fn status_lines(status: &Value) -> Result<Vec<String>, String> {
    let health = status["status"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("factory_status: the answer has no status")?;
    let mut lines = vec![if status["stale"].as_bool() == Some(true) {
        format!("health {} stale", one_line(health))
    } else {
        format!("health {}", one_line(health))
    }];
    let output: Vec<&str> = status["output"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    push_list(&mut lines, "output", output.iter().map(|l| one_line(l)));
    match &status["paused"] {
        Value::Bool(p) => lines.push(format!("paused {}", if *p { "yes" } else { "no" })),
        Value::Null => {}
        other => lines.push(format!("paused {}", one_line(&other.to_string()))),
    }
    for key in ["limit", "queue"] {
        if let Some(p) = pairs(&status[key]) {
            lines.push(format!("{key} {p}"));
        }
    }
    let cycles = status["cycles"].as_array().into_iter().flatten().map(|c| {
        let word = |k: &str| c[k].as_str().map_or("-".to_owned(), one_line);
        let issue = c["issue"]
            .as_u64()
            .map_or("-".to_owned(), |n| n.to_string());
        let mut line = format!("{issue} {} {}", word("status"), word("step"));
        if let Some(at) = c["startedAt"].as_str() {
            line.push_str(&format!(" since {}", one_line(at)));
        }
        line
    });
    push_list(&mut lines, "cycle", cycles);
    let planning = status["planning"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let issue = p["issue"]
                .as_u64()
                .or_else(|| p["number"].as_u64())
                .or_else(|| p.as_u64())
                .map_or("-".to_owned(), |n| n.to_string());
            match p["turn"].as_u64() {
                Some(t) => format!("{issue} turn {t}"),
                None => issue,
            }
        });
    push_list(&mut lines, "planning", planning);
    for key in ["demand", "platform"] {
        if let Some(p) = pairs(&status[key]) {
            lines.push(format!("{key} {p}"));
        }
    }
    if let Some(r) = status["repo"].as_str() {
        lines.push(format!("repo {}", one_line(r)));
    }
    if let Some(t) = status["generatedAt"].as_str() {
        lines.push(format!("generated {}", one_line(t)));
    }
    const SHOWN: [&str; 12] = [
        "api", "status", "stale", "output", "paused", "limit", "queue", "cycles", "planning",
        "demand", "platform", "repo",
    ];
    let more: Vec<&str> = status
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k.as_str())
        .filter(|k| !SHOWN.contains(k) && *k != "generatedAt" && *k != "time")
        .collect();
    if !more.is_empty() {
        lines.push(one_line(&format!(
            "more {} (status --json)",
            more.join(" ")
        )));
    }
    Ok(lines)
}

/// `items` as lines that begin with `word`, at most STATUS_ITEMS_MAX of
/// them, then one line that says how many were left out.
fn push_list(lines: &mut Vec<String>, word: &str, items: impl Iterator<Item = String>) {
    let items: Vec<String> = items.collect();
    for item in items.iter().take(STATUS_ITEMS_MAX) {
        lines.push(one_line(&format!("{word} {item}")));
    }
    if items.len() > STATUS_ITEMS_MAX {
        lines.push(format!(
            "{word} ... {} more (status --json)",
            items.len() - STATUS_ITEMS_MAX
        ));
    }
}

/// An object's values that fit on a line, as `key=value`: a list as its
/// length, a nested object left out. `None` for no object or nothing to say.
fn pairs(v: &Value) -> Option<String> {
    let words: Vec<String> = v
        .as_object()?
        .iter()
        .filter_map(|(k, v)| match v {
            Value::Null | Value::Object(_) => None,
            Value::Array(a) => Some(format!("{k}={}", a.len())),
            Value::String(s) => Some(format!("{k}={s}")),
            other => Some(format!("{k}={other}")),
        })
        .collect();
    (!words.is_empty()).then(|| one_line(&words.join(" ")))
}

/// `text` on one line of at most STATUS_LINE_MAX characters: each run of
/// white space one space, and a cut marked with `...`.
fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(STATUS_LINE_MAX) {
        Some((at, _)) => format!("{}...", &flat[..at]),
        None => flat,
    }
}

/// How old the health file may be and still be believed, as `tehas status`
/// believes it: ten minutes.
pub const HEALTH_STALE_SECONDS: i64 = 600;

/// The sweep's lines from the factory's health page (`GET /health`, tehas
/// `tehasbot health`), read when `/mcp` refused the request with `refused`,
/// at `now`, seconds since the epoch. The first line says where they came
/// from. The page names no stopped issues, only how many, so there are no
/// `stopped` lines: a caller that tracks stops must not take their absence
/// for none.
pub fn health_sweep(health: &Value, now: i64, refused: u16) -> Result<Vec<String>, String> {
    let status = Status::read(&status_of_health(health, now)?)?;
    let mut lines = vec![format!("source health-page (mcp refused: {refused})")];
    lines.extend(sweep(&status, &[], &BTreeMap::new())?);
    Ok(lines)
}

/// A `factory_status` answer from the health page, with the keys `sweep`
/// reads: the page keeps the queue, the cycles, the demand, the limit and
/// the pause under `checks`. A page whose time is missing, unreadable or more
/// than [`HEALTH_STALE_SECONDS`] before `now` is stale.
pub fn status_of_health(health: &Value, now: i64) -> Result<Value, String> {
    let state = health["status"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("health: the page has no status")?;
    let checks = &health["checks"];
    let stale = health["time"]
        .as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .is_none_or(|t| now - t.timestamp() > HEALTH_STALE_SECONDS);
    let pause = &checks["pause"];
    let paused = checks["queue"]["paused"].as_bool() == Some(true)
        || !pause["flag"].is_null()
        || pause["label"].as_bool() == Some(true)
        || pause["lifted"].as_bool() == Some(true);
    Ok(serde_json::json!({
        "status": state,
        "output": health["output"],
        "stale": stale,
        "paused": paused,
        "limit": checks["limit"],
        "queue": checks["queue"],
        "cycles": checks["cycles"],
        "demand": checks["demand"],
    }))
}
