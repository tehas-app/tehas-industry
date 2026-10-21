//! The gateway's token totals for `industry status` (spec, "The model
//! gateway", Counting). The gateway writes the records and totals them;
//! industry only reads the file and asks for those totals, so it calls the
//! gateway nothing and works while it runs.
//!
//! A line that does not parse is counted as unreadable, and a request whose
//! usage the gateway could not read is counted as unknown. Neither is zero:
//! a total of 0 tokens means every request said how many it used.

use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use gateway::records::{Record, Span};
use serde::Serialize;

/// What `industry status --records` shows: the day of `now` and the hour of
/// `now`, each with its totals per factory, pool and model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Totals {
    /// The day the totals were read for, UTC (`2026-10-17`).
    pub day: String,
    /// The hour the totals were read for, UTC (`2026-10-17T13`).
    pub hour: String,
    pub day_totals: Vec<Group>,
    pub hour_totals: Vec<Group>,
    /// Lines of the file that did not parse, counted, not skipped.
    pub unreadable: u64,
}

/// The requests and tokens of one factory, pool and model in one span.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    /// The hour or the day, UTC.
    pub at: String,
    pub factory: String,
    pub pool: String,
    /// The model, or "-" when the record has none.
    pub model: String,
    pub requests: u64,
    /// Requests whose usage could not be read, kept apart from zero.
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
}

/// Read the gateway's records in `path` and total them for the day and the
/// hour of `now`. The whole file is read, so the day's records count as
/// soon as the gateway has written any.
pub fn read(path: &Path, now: DateTime<Utc>) -> Result<Totals, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(totals(&text, now))
}

/// Total the lines of a records file, as `read` does, for a caller that has
/// the text already. A line that does not parse is counted and dropped.
pub fn totals(text: &str, now: DateTime<Utc>) -> Totals {
    let stamp = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let (day, hour) = (stamp[..10].to_owned(), stamp[..13].to_owned());

    let mut records: Vec<Record> = Vec::new();
    let mut unreadable = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Record>(line) {
            Ok(r) => records.push(r),
            Err(_) => unreadable += 1,
        }
    }

    Totals {
        day: day.clone(),
        hour: hour.clone(),
        day_totals: groups(&records, Span::Day, &day),
        hour_totals: groups(&records, Span::Hour, &hour),
        unreadable,
    }
}

/// The totals the gateway makes for `span`, kept for the rows of `at` and
/// named as industry names them. The gateway's own order is kept.
fn groups(records: &[Record], span: Span, at: &str) -> Vec<Group> {
    gateway::records::totals(records, span)
        .into_iter()
        .filter(|(key, _)| key.at == at)
        .map(|(key, t)| Group {
            at: key.at,
            factory: key.caller,
            pool: key.pool,
            model: if key.model.is_empty() {
                "-".to_owned()
            } else {
                key.model
            },
            requests: t.requests,
            unknown: t.unknown,
            input: t.input,
            output: t.output,
            cached: t.cached,
        })
        .collect()
}

/// The totals for a person: the day first, the hour under it, each one line
/// per factory, pool and model. `width` lines up the names with the
/// factories above them.
pub fn render(t: &Totals, width: usize) -> String {
    let mut out = Vec::new();
    section(
        &mut out,
        &format!("tokens today {}", t.day),
        &t.day_totals,
        width,
    );
    section(
        &mut out,
        &format!("tokens this hour {}", t.hour),
        &t.hour_totals,
        width,
    );
    if t.unreadable > 0 {
        out.push(format!(
            "{} record line{} did not read",
            t.unreadable,
            if t.unreadable == 1 { "" } else { "s" }
        ));
    }
    out.join("\n")
}

fn section(out: &mut Vec<String>, heading: &str, rows: &[Group], width: usize) {
    out.push(format!("{heading}:"));
    if rows.is_empty() {
        out.push("  nothing recorded".to_owned());
        return;
    }
    for g in rows {
        let unknown = if g.unknown > 0 {
            format!("  {} unknown", g.unknown)
        } else {
            String::new()
        };
        out.push(format!(
            "  {:width$}  {:width$}  {:20}  {} req  in {}  out {}  cached {}{unknown}",
            g.factory, g.pool, g.model, g.requests, g.input, g.output, g.cached,
        ));
    }
}
