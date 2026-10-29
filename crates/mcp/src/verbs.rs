//! The skill's adapter verbs, shaped from MCP answers into what its SSH path
//! prints, so the scripts above the adapter read one form either way.

use serde_json::{Map, Value};

/// The `factory status --sweep` lines (skills/millwright/scripts/factory)
/// from a `factory_status` answer and a `factory_issues` answer for the
/// stage `stopped`.
pub fn sweep(status: &Value, stopped: &Value) -> Result<Vec<String>, String> {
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
    let in_line = count(&status["queue"]["inLine"]);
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
    let building = count(&status["queue"]["building"]) > 0
        || status["cycles"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|c| c["running"].as_bool() == Some(true));
    let free = u64::from(!blocked && (in_line == 0 || !building));
    lines.push(format!("free {free}"));
    lines.push(format!("waiting {}", count(&status["demand"]["waiting"])));
    lines.push(format!("queued {in_line}"));
    for issue in stopped["stopped"].as_array().into_iter().flatten() {
        let Some(n) = issue["number"].as_u64() else {
            continue;
        };
        let at = issue["updatedAt"].as_str().unwrap_or("-");
        lines.push(format!("stopped {n} {at}"));
    }
    Ok(lines)
}

/// A count the server gives as a number, or as a list of what it counts.
fn count(v: &Value) -> u64 {
    match v {
        Value::Number(n) => n.as_u64().unwrap_or(0),
        Value::Array(a) => a.len() as u64,
        _ => 0,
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
