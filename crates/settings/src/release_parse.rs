//! An app release's declaration, the file `.tehas/release` in the app's
//! repository at the tag being deployed. The format is industry's own; tehas
//! does not define it. A maintainer writes it by hand:
//!
//! ```text
//! # the state store this release writes
//! schema = 9
//! rollback = both
//! min-rollback = 9
//! ```
//!
//! Exactly the three keys `schema`, `rollback` and `min-rollback`, each once,
//! one `key = value` per line. Whitespace around the key and the value is
//! allowed. Blank lines are skipped, and so is a line whose first
//! non-whitespace character is `#`; a `#` later in a line is part of the
//! value. Keys and words are lowercase exactly, and nothing is unquoted.
//!
//! The file is read whole and every problem is listed, so a deploy stops
//! with all of them at once (AGENTS.md rule 2). A missing key is a problem,
//! never a default. A repeated key is a problem even with the same value:
//! the later line must not silently win, as it does in [`crate::envfile`].
//!
//! This module only reads text. Reading the file at a tag is the caller's.

use std::fmt;

/// What a release declares about the tehas state store it writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReleaseReport {
    /// The state store schema this release writes: the number `store check`
    /// reports, not the analytics store's.
    pub schema: u64,
    /// Whether the app may move back from this release, and at what cost.
    pub rollback: Rollback,
    /// A ceiling, not a floor, despite the name: the highest state store
    /// schema this release's data tolerates being read by, so the highest
    /// schema a deploy from this release may move to. A release that raises
    /// the schema must raise `min-rollback` in its successor, or this
    /// ceiling blocks that successor.
    pub min_rollback: u64,
}

/// A release's `rollback` word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rollback {
    /// `both`: the app may move forward to it and back from it.
    Both,
    /// `forward-only`: the app may not move back from it.
    ForwardOnly,
    /// `data-loss`: moving back from it loses data written since.
    DataLoss,
}

impl Rollback {
    fn from_word(word: &str) -> Option<Rollback> {
        match word {
            "both" => Some(Rollback::Both),
            "forward-only" => Some(Rollback::ForwardOnly),
            "data-loss" => Some(Rollback::DataLoss),
            _ => None,
        }
    }
}

/// The word the file uses, so what this prints always parses back.
impl fmt::Display for Rollback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Rollback::Both => "both",
            Rollback::ForwardOnly => "forward-only",
            Rollback::DataLoss => "data-loss",
        })
    }
}

const KEYS: [&str; 3] = ["schema", "rollback", "min-rollback"];

/// The declaration `text` holds, or every problem with it. `path` names the
/// file in each message, so a caller passes `.tehas/release` as it is.
pub fn parse(path: &str, text: &str) -> Result<ReleaseReport, Vec<String>> {
    let mut problems = Vec::new();
    // The line each key was first set on, and the value it holds if usable.
    let mut seen: [Option<usize>; 3] = [None; 3];
    let mut schema = None;
    let mut rollback = None;
    let mut min_rollback = None;

    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            problems.push(format!("{path}: line {n}: not key = value"));
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if key.is_empty() {
            problems.push(format!("{path}: line {n}: not key = value"));
            continue;
        }
        let Some(k) = KEYS.iter().position(|&known| known == key) else {
            problems.push(format!(
                "{path}: line {n}: {key:?} is not a key (schema, rollback, min-rollback)"
            ));
            continue;
        };
        if let Some(first) = seen[k] {
            problems.push(format!(
                "{path}: line {n}: {key} is set again (first on line {first})"
            ));
            continue;
        }
        seen[k] = Some(n);
        if value.is_empty() {
            problems.push(format!("{path}: line {n}: {key} is empty"));
            continue;
        }
        match key {
            "rollback" => match Rollback::from_word(value) {
                Some(r) => rollback = Some(r),
                None => problems.push(format!(
                    "{path}: line {n}: rollback {value:?} is not both, forward-only or data-loss"
                )),
            },
            _ => match number(value) {
                Some(v) if key == "schema" => schema = Some(v),
                Some(v) => min_rollback = Some(v),
                None => problems.push(format!(
                    "{path}: line {n}: {key} {value:?} is a malformed number"
                )),
            },
        }
    }

    for (k, key) in KEYS.iter().enumerate() {
        if seen[k].is_none() {
            problems.push(format!("{path}: {key} is missing"));
        }
    }

    match (schema, rollback, min_rollback) {
        (Some(schema), Some(rollback), Some(min_rollback)) if problems.is_empty() => {
            Ok(ReleaseReport {
                schema,
                rollback,
                min_rollback,
            })
        }
        _ => Err(problems),
    }
}

/// A whole number written plainly: ASCII digits with no sign and no leading
/// zero, within u64. Anything else, an overflow included, is malformed.
fn number(text: &str) -> Option<u64> {
    let plain = text.bytes().all(|b| b.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    if !plain {
        return None;
    }
    text.parse().ok()
}
