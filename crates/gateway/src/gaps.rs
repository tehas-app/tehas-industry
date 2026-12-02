//! The gaps in the records: when the writer lost records it could not hold,
//! and a person's account of what they cost. One file, `gaps.jsonl` beside
//! the records, one event a line.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Records lost from `from`, when the failure that lost them began, to `to`,
/// when writing worked again. No `to` while it is open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub lost: u64,
}

/// Why a gap was not reconciled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No gap that is closed and not yet reconciled begins then.
    NoGap(String),
    /// The file could not be read or written.
    Failed(String),
}

/// The reconciled gaps beside `records`, each with the tokens a person said
/// it cost.
pub fn reconciled(_records: &Path) -> Result<Vec<(Gap, u64)>, String> {
    Ok(Vec::new())
}

/// Record that the gap beside `records` that began at `from` cost `tokens`,
/// said by `by` at `at`.
pub fn reconcile(
    _records: &Path,
    from: DateTime<Utc>,
    _tokens: u64,
    _by: &str,
    _at: DateTime<Utc>,
) -> Result<Gap, Refusal> {
    Err(Refusal::NoGap(from.to_rfc3339()))
}
