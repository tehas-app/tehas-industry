//! What the industry MCP server's own tools read (docs/mcp.md): the
//! scheduler's snapshot for `industry_schedule` and the gateway's totals for
//! `industry_spend`. Each is one factory's, as the server asks for one
//! factory a caller may read. Both are reads of records others write: the
//! loop writes the snapshot each turn, and the gateway writes its records,
//! which the same reader as `usage --json` totals. Nothing here changes a
//! limit or a priority.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::status;
use crate::usage_db;

/// `factory`'s place in the schedule, from the snapshot the loop left in its
/// state directory `state`, read at `now`. A snapshot that is not there or
/// does not read, and a factory it does not hold, are each an error and not
/// an empty answer: the loop has not decided anything for it yet.
pub fn schedule(state: &Path, factory: &str, now: DateTime<Utc>) -> Result<Value, String> {
    let snapshot = crate::load_status(state)?;
    let answer = status::schedule(&snapshot, factory, now.timestamp())
        .ok_or_else(|| format!("{factory}: not in the loop's last snapshot"))?;
    serde_json::to_value(answer).map_err(|e| e.to_string())
}

/// `factory`'s token totals from the gateway's records file `records`, read
/// at `now`: `usage --json`'s answer, by hour for the last 24 hours and by
/// day for the last 30, per pool and model. A request whose usage the gateway
/// could not read is counted in `unknown`, and a records file that does not
/// read is an error, never a total of zero.
pub fn spend(records: &Path, factory: &str, now: DateTime<Utc>) -> Result<Value, String> {
    let answer = usage_db::answer_at(records, now, factory)?;
    serde_json::to_value(answer).map_err(|e| e.to_string())
}
