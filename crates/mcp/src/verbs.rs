//! The skill's adapter verbs, shaped from MCP answers into what its SSH path
//! prints, so the scripts above the adapter read one form either way.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// The `factory status --sweep` lines (skills/millwright/scripts/factory)
/// from a `factory_status` answer, a `factory_issues` answer for the stage
/// `stopped`, and the newest work run of each stopped issue where it was
/// read (`factory_sessions`). A stop whose newest run was a refused start
/// carries the word `refused`.
pub fn sweep(
    status: &Value,
    stopped: &Value,
    newest: &BTreeMap<u64, Value>,
) -> Result<Vec<String>, String> {
    let health = status["status"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("factory_status: the answer has no status")?;
    let stale = status["stale"].as_bool() == Some(true);
    let mut lines = vec![if stale {
        "health stale".to_owned()
    } else {
        match status["output"].as_str().map(str::trim) {
            Some(why) if !why.is_empty() => format!("health {health} {why}"),
            _ => format!("health {health}"),
        }
    }];
    let in_line = count(&status["queue"]["inLine"], "queue.inLine")?.unwrap_or(0);
    // The server does not say how many slots the factory has or how many
    // are free. Nothing starts while it is paused, stale or without a
    // limit it can use. With nothing building, a slot is free: inLine
    // counts issues the dispatcher holds (an open blocker, an open planning
    // session), so a held issue does not mean the slot was taken. With a
    // cycle building and issues in line, the line may be waiting for that
    // slot. Otherwise a slot may be free, and one is the most that is known.
    let blocked = stale
        || status["paused"].as_bool() == Some(true)
        || matches!(
            status["limit"]["state"].as_str(),
            Some("expired" | "unreadable")
        );
    let building = count(&status["queue"]["building"], "queue.building")?.unwrap_or(0) > 0
        || status["cycles"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c["running"].as_bool() == Some(true));
    let free = u64::from(!blocked && (in_line == 0 || !building));
    lines.push(format!("free {free}"));
    let waiting = count(&status["demand"]["waiting"], "demand.waiting")?.unwrap_or(0);
    lines.push(format!("waiting {waiting}"));
    lines.push(format!("queued {in_line}"));
    for issue in stopped["stopped"].as_array().into_iter().flatten() {
        let Some(n) = issue["number"].as_u64() else {
            continue;
        };
        let at = issue["updatedAt"].as_str().unwrap_or("-");
        if newest.get(&n).is_some_and(|run| refused(run, n)) {
            lines.push(format!("stopped {n} {at} refused"));
        } else {
            lines.push(format!("stopped {n} {at}"));
        }
    }
    Ok(lines)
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
    let status = status_of_health(health, now)?;
    let mut lines = vec![format!("source health-page (mcp refused: {refused})")];
    lines.extend(sweep(&status, &Value::Null, &BTreeMap::new())?);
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

/// The issue numbers of a `factory_issues` answer for the stage `stopped`.
pub fn stopped_issues(stopped: &Value) -> Vec<u64> {
    stopped["stopped"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["number"].as_u64())
        .collect()
}

/// Whether a `factory_sessions` run of issue `n` is a start the factory
/// refused before any step ran. Its cause is only in the park comment, and
/// both retry boxes would rerun the same refusal.
pub fn refused(run: &Value, n: u64) -> bool {
    run["issue"].as_u64() == Some(n)
        && run["outcome"].as_str() == Some("refused")
        && run["failedStep"].as_str().is_none_or(str::is_empty)
}

/// A count of a `factory_status` answer, such as `queue.building`, which
/// the server gives as a whole number or as a list of what it counts.
/// `None` when the answer leaves it out. Anything else is an error naming
/// `field`: a damaged count read as 0 would show a busy factory as idle.
pub fn count(v: &Value, field: &str) -> Result<Option<u64>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("factory_status: {field} is {n}, not a whole number")),
        Value::Array(a) => Ok(Some(a.len() as u64)),
        other => Err(format!(
            "factory_status: {field} is {other}, not a number or a list"
        )),
    }
}

/// One run of `factory_sessions` with the keys of the SSH path's
/// `tehas history --json` `.cycles[]` where the two differ. The rest is kept
/// as the server gives it. `issue` fills in the number for a run that does
/// not carry it.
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

/// Whether a run has ended: `tehas history` lists only those.
pub fn ended(run: &Value) -> bool {
    run["ended"].as_str().is_some_and(|s| !s.is_empty())
}
