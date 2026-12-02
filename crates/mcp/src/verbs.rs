//! The skill's adapter verbs, shaped from MCP answers into what its SSH path
//! prints, so the scripts above the adapter read one form either way.

use std::collections::BTreeMap;

use factory_api::mcp::{Session, Status, StatusLines, status_of_health};
use serde_json::{Map, Value};

/// The `factory status --sweep` lines (skills/millwright/scripts/factory)
/// that a `factory_status` answer gives: health, free, waiting and queued.
/// The `stopped` lines are not here: the adapter reads which issues are
/// stopped from GitHub's labels, as its SSH path does, and the factory's
/// ticket lists are not read (#826). [`refused`] adds the word to a stop.
pub fn sweep(status: &Status) -> Result<Vec<String>, String> {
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
    Ok(lines)
}

/// `refused <n>` for each issue whose newest work run, where it was read
/// (`factory_sessions`), was a start the factory refused before any step.
/// An issue whose run was not read has no line here: [`not_read`] says it,
/// so no silence passes for a run that was not a refusal.
pub fn refused(newest: &BTreeMap<u64, Session>) -> Vec<String> {
    newest
        .iter()
        .filter(|(n, run)| run.refused_start(**n))
        .map(|(n, _)| format!("refused {n}"))
        .collect()
}

/// The line of an issue whose newest work run the sessions did not give:
/// the word of a refusal is unknown for it, and it is never said as no
/// refusal.
pub fn not_read(issue: u64) -> String {
    format!("not read {issue}")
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
/// planning <issue> [turn <n>]              or `planning not read`
/// demand <key>=<value> ...
/// platform <key>=<value> ...
/// repo <repo>
/// generated <time>
/// more <key> ...                          keys left to status --json
/// ```
///
/// A list longer than STATUS_ITEMS_MAX ends with `<word> ... <k> more`. An
/// answer with no status is an error, as in `sweep`.
pub fn status_lines(status: &StatusLines) -> Result<Vec<String>, String> {
    let health = one_line(status.health()?);
    let mut lines = vec![if status.stale == Some(true) {
        format!("health {health} stale")
    } else {
        format!("health {health}")
    }];
    let output: Vec<&str> = status
        .output
        .as_deref()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    push_list(&mut lines, "output", output.iter().map(|l| one_line(l)));
    if let Some(p) = status.paused {
        lines.push(format!("paused {}", if p { "yes" } else { "no" }));
    }
    for (key, map) in [("limit", &status.limit), ("queue", &status.queue)] {
        if let Some(p) = pairs(map) {
            lines.push(format!("{key} {p}"));
        }
    }
    let cycles = status.cycles.iter().map(|c| {
        let word = |w: &Option<String>| w.as_deref().map_or("-".to_owned(), one_line);
        let issue = c.issue.map_or("-".to_owned(), |n| n.to_string());
        let mut line = format!("{issue} {} {}", word(&c.status), word(&c.step));
        if let Some(at) = &c.started_at {
            line.push_str(&format!(" since {}", one_line(at)));
        }
        line
    });
    push_list(&mut lines, "cycle", cycles);
    match &status.planning {
        Some(planning) => {
            let planning = planning.iter().map(|p| {
                let issue = p.issue.map_or("-".to_owned(), |n| n.to_string());
                match p.turn {
                    Some(t) => format!("{issue} turn {t}"),
                    None => issue,
                }
            });
            push_list(&mut lines, "planning", planning);
        }
        // Not read is not "no planning": say so rather than print nothing.
        None => lines.push("planning not read".to_owned()),
    }
    for (key, map) in [("demand", &status.demand), ("platform", &status.platform)] {
        if let Some(p) = pairs(map) {
            lines.push(format!("{key} {p}"));
        }
    }
    if let Some(r) = &status.repo {
        lines.push(format!("repo {}", one_line(r)));
    }
    if let Some(t) = &status.generated_at {
        lines.push(format!("generated {}", one_line(t)));
    }
    let more = status.more();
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
/// length, a nested object left out. `None` for nothing to say.
fn pairs(map: &Map<String, Value>) -> Option<String> {
    let words: Vec<String> = map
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

/// The sweep's lines from the factory's health page (`GET /health`, tehas
/// `tehasbot health`), read when `/mcp` refused the request with `refused`,
/// at `now`, seconds since the epoch. The first line says where they came
/// from. Like [`sweep`], it has no `stopped` lines.
pub fn health_sweep(health: &Value, now: i64, refused: u16) -> Result<Vec<String>, String> {
    let status = Status::read(&status_of_health(health, now)?)?;
    let mut lines = vec![format!("source health-page (mcp refused: {refused})")];
    lines.extend(sweep(&status)?);
    Ok(lines)
}
