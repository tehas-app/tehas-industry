//! The gateway's token totals for `industry status` (spec, "The model
//! gateway", Counting). The gateway writes the records and totals them;
//! industry only reads the file and asks for those totals, so it calls the
//! gateway nothing and works while it runs.
//!
//! A line that does not parse is counted as unreadable, and a request whose
//! usage the gateway could not read is counted as unknown. Neither is zero:
//! a total of 0 tokens means every request said how many it used.

use std::io::{BufRead, BufReader};
use std::path::Path;

use chrono::{DateTime, Utc};
use gateway::records::{Record, Span, span_at};
use serde::Serialize;

/// The largest records file `read` takes. The gateway appends one line per
/// request for its whole life and nothing prunes the file, so an
/// operator-supplied `--records` path has no bound of its own; past this the
/// command says the file is too large rather than using all the memory.
pub const MAX_RECORDS_BYTES: u64 = 64 * 1024 * 1024;

/// The model column of the report, padded so the counters line up. The
/// factory and pool columns take their width from the factories above.
const MODEL_WIDTH: usize = 20;

/// What `industry status --records` shows: the day of `now` and the hour of
/// `now`, each with its totals per factory, pool and model. `day`, `hour`
/// and `Group::at` restate the spans of `now` and are kept for the JSON
/// contract of `status --json --records`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Totals {
    /// The day the totals were read for, UTC (`2026-10-17`).
    pub day: String,
    /// The hour the totals were read for, UTC (`2026-10-17T13`).
    pub hour: String,
    pub day_totals: Vec<Group>,
    pub hour_totals: Vec<Group>,
    /// Lines of the file that did not read, counted, not skipped.
    pub unreadable: u64,
    /// What the first line that did not read said, bounded, so a schema the
    /// gateway no longer writes is named and not just counted.
    pub first_error: Option<String>,
}

impl Totals {
    /// The snapshot as `status --json` prints it, with these totals under
    /// `usage`. One owner for the wire shape: the merged object is built
    /// from the two typed parts, so `usage` cannot go missing.
    pub fn merged_with<S: Serialize>(&self, snapshot: &S) -> serde_json::Value {
        #[derive(Serialize)]
        struct WithUsage<'a, S: Serialize + 'a> {
            #[serde(flatten)]
            snapshot: &'a S,
            usage: &'a Totals,
        }
        serde_json::to_value(WithUsage {
            snapshot,
            usage: self,
        })
        .expect("a snapshot and its totals are JSON")
    }
}

/// The requests and tokens of one factory, pool and model in one span: a
/// projection of the gateway's `Key` and `Total`, which do not derive
/// `Serialize`, so a counter the gateway adds has to be added here too.
/// The names come from the records file and are kept as the file has them:
/// `render` is what makes them safe to print.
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
/// hour of `now`: both sections are the totals of one read of one file at
/// one instant. The file is read line by line, so the day's records count
/// as soon as the gateway has written any, and no whole file is held: the
/// gateway appends one line per request for its whole life.
pub fn read(path: &Path, now: DateTime<Utc>) -> Result<Totals, String> {
    // The gateway makes the file; an operator points `--records` at it, so
    // nothing bounds its size for us. A file past the limit is said, not
    // read: a total that was never counted is not a total of zero either.
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if size.len() > MAX_RECORDS_BYTES {
        return Err(format!(
            "{}: {} bytes is more than {}",
            path.display(),
            size.len(),
            MAX_RECORDS_BYTES,
        ));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // A directory opens and reads as nothing at all, which would be reported
    // as a file of no records. It is said instead.
    if !file.metadata().map(|m| m.is_file()).unwrap_or(true) {
        return Err(format!("{}: not a file", path.display()));
    }
    Ok(totals_from(lines_of(file), now))
}

/// The lines of an open records file, one at a time, so nothing holds the
/// whole file. A line the reader cannot read ends the count: the rows after
/// an I/O failure are unknown, not absent, and the caller has already said
/// how big it will allow.
fn lines_of(file: std::fs::File) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(file);
    std::iter::from_fn(move || {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(line),
            Err(_) => None,
        }
    })
}

/// Total the lines of a records file, as `read` does, for a caller that has
/// the text already. A line that does not parse is counted and dropped.
pub fn totals(text: &str, now: DateTime<Utc>) -> Totals {
    totals_from(text.lines(), now)
}

/// The same over any source of lines, so `read` streams and never holds the
/// whole file. `now` is read once, so both sections are totals of one file
/// at one instant.
fn totals_from(lines: impl Iterator<Item = impl AsRef<str>>, now: DateTime<Utc>) -> Totals {
    let day = span_at(&now, Span::Day);
    let hour = span_at(&now, Span::Hour);

    let mut records: Vec<Record> = Vec::new();
    let mut unreadable = 0;
    let mut first_error: Option<String> = None;
    for (n, line) in lines.enumerate() {
        let line = line.as_ref();
        if line.trim().is_empty() {
            continue;
        }
        // The gateway's own key is read out of the `"time"` field rather
        // than searched for in the line, so a name or a model that happens
        // to look like a date cannot keep a row out of the totals, and the
        // parse stays the one that says what a line is. A row of another
        // span costs the whole `serde_json` parse and a `DateTime` today,
        // and is thrown away a moment later.
        if !starts_in_span(line, &day, &hour) {
            continue;
        }
        match serde_json::from_str::<Record>(line) {
            Ok(r) => records.push(r),
            Err(e) => {
                unreadable += 1;
                if first_error.is_none() {
                    first_error = Some(bound(&format!("line {}: {e}", n + 1)));
                }
            }
        }
    }

    Totals {
        day_totals: groups(&records, Span::Day, &day),
        hour_totals: groups(&records, Span::Hour, &hour),
        day,
        hour,
        unreadable,
        first_error,
    }
}

/// Does this line of the file carry a record of `day` or of `hour`? The
/// stamp is read out of the `"time"` field, not searched for in the line: a
/// name or a model that happens to look like a date cannot keep a row out of
/// the totals, and a line with no `"time"` at all goes to the parser, which
/// is what counts it as one that did not read.
fn starts_in_span(line: &str, day: &str, hour: &str) -> bool {
    let Some(rest) = line.split_once("\"time\":\"").map(|(_, v)| v) else {
        return true; // no time to read: let the parser say what it is
    };
    let stamp = rest.split('"').next().unwrap_or("");
    stamp.starts_with(day) || stamp.starts_with(hour)
}

/// A parse message, kept to a line: it names a schema mismatch, and is not
/// given the whole of a bad line to repeat.
fn bound(e: &str) -> String {
    const LIMIT: usize = 200;
    let cut = e.char_indices().nth(LIMIT).map_or(e.len(), |(i, _)| i);
    let mut s = e[..cut].to_owned();
    if cut < e.len() {
        s.push('…');
    }
    s
}

/// The totals the gateway makes for `span`, kept for the rows of `at` and
/// named as industry names them. The gateway's order is kept.
fn groups(records: &[Record], span: Span, at: &str) -> Vec<Group> {
    gateway::records::totals(records, span)
        .into_iter()
        .filter(move |(key, _)| key.at == at)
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
/// per factory, pool and model. `width` is the name column of the factories
/// block above, and lines the names up with it.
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
            "{} record line{} did not read{}",
            t.unreadable,
            if t.unreadable == 1 { "" } else { "s" },
            match &t.first_error {
                Some(e) => format!(": {e}"),
                None => String::new(),
            }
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
            "  {:width$}  {:width$}  {:MODEL_WIDTH$}  {} req  in {}  out {}  cached {}{unknown}",
            printable(&g.factory),
            printable(&g.pool),
            printable(&g.model),
            g.requests,
            g.input,
            g.output,
            g.cached,
        ));
    }
}

/// A name from the records file as it can be printed. The gateway checks the
/// factory and the pool with `settings::is_name`, but the model comes from a
/// request body, and the file holds only what was appended to it: nothing in
/// it may reach the terminal as a control character, a newline or an escape
/// sequence, which would forge a row of the report. The name is kept whole,
/// so the totals still name what they counted.
fn printable(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '.' } else { c })
        .collect()
}
