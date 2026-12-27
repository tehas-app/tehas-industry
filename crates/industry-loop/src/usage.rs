//! The gateway's token totals (spec, "The model gateway", Counting), for
//! `industry status` and for the gate's `usage --json`. The gateway writes the
//! records and totals them; industry only reads the file and asks for those
//! totals, so it calls the gateway nothing and works while it runs.
//!
//! A line that does not parse is counted as unreadable, and a request whose
//! usage the gateway could not read is counted as unknown. Neither is zero:
//! a total of 0 tokens means every request said how many it used.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use gateway::records::{Gap, Health, Key, Record, Span, Tokens, Total, span_at};
use serde::{Deserialize, Serialize};
pub use wire::{
    Answer, Flight, Flow, Group, IssueTokens, LIVE_SECONDS, LiveLine, NO_PERSON, SecondsRow,
    UsageSeconds as Seconds,
};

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
    /// The view as `status --json` prints it, with these totals under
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

/// Read the gateway's records in `path`, and the files rotated from it
/// today, and total them for the day and the hour of `now`: both sections are
/// the totals of one read at one instant. The files are read line by line
/// and only the records of the day are kept, so no file size is too large. A
/// file rotated before today holds nothing of today: a record is written
/// after its own time.
pub fn read(path: &Path, now: DateTime<Utc>) -> Result<Totals, String> {
    // Line numbers in `first_error` count through the files, oldest first.
    totals_read(
        open_today(path, now)?
            .into_iter()
            .flat_map(|(file, name)| lines_of(file, name)),
        now,
    )
}

/// Opens today's rotated files and `path` itself, oldest first, each with
/// the name its read errors are said under. To find them, `rotated_files`
/// lists the folder and reads the start of every rotated file. `lines_of`
/// reads the records as `totals_read` takes their lines.
fn open_today(path: &Path, now: DateTime<Utc>) -> Result<Vec<(std::fs::File, String)>, String> {
    let today = now.format("%Y%m%d").to_string();
    let stem = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let mut files: Vec<PathBuf> = crate::usage_db::rotated_files(path)?
        .into_iter()
        .map(|(p, _, _)| p)
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_prefix(&format!("{stem}-")))
                .is_some_and(|stamp| stamp.get(..8).is_some_and(|day| day >= today.as_str()))
        })
        .collect();
    files.push(path.to_path_buf());
    let mut opened = Vec::new();
    for f in &files {
        let file = std::fs::File::open(f).map_err(|e| format!("{}: {e}", f.display()))?;
        // A directory opens and reads as nothing at all, which would be
        // reported as a file of no records. It is said instead.
        if !file.metadata().map(|m| m.is_file()).unwrap_or(true) {
            return Err(format!("{}: not a file", f.display()));
        }
        opened.push((file, f.display().to_string()));
    }
    Ok(opened)
}

/// Total lines that may fail to read. The rows after a failed read are
/// unknown, not absent, so totals of the lines before it would print as a
/// clean count: a failed read is the caller's error, and no totals are
/// given.
fn totals_read(
    lines: impl Iterator<Item = Result<String, String>>,
    now: DateTime<Utc>,
) -> Result<Totals, String> {
    let mut failed = None;
    let totals = totals_from(
        lines.map_while(|line| line.map_err(|e| failed = Some(e)).ok()),
        now,
    );
    match failed {
        Some(e) => Err(e),
        None => Ok(totals),
    }
}

/// The lines of an open records file, one at a time, so nothing holds the
/// whole file. A line the reader cannot read is an error naming `name` and
/// the byte it starts at, and ends the lines.
fn lines_of(file: impl Read, name: String) -> impl Iterator<Item = Result<String, String>> {
    let mut reader = BufReader::new(file);
    let mut at: u64 = 0;
    let mut done = false;
    std::iter::from_fn(move || {
        if done {
            return None;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => None,
            Ok(n) => {
                at += n as u64;
                Some(Ok(line))
            }
            Err(e) => {
                done = true;
                Some(Err(format!(
                    "{name}: byte {at}: {e}; the totals would be incomplete"
                )))
            }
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

// --- What a factory or a pool has spent (spec, "Limits, later") --------------

/// The `"YYYY-MM"` of `when`, the span a month budget is read over. The
/// gateway keeps no month rows (its spans are the minute, the hour and the
/// day), so a month is the day rows of its calendar month, in UTC, which is
/// also what `industry status` names a day by.
pub fn month(when: &DateTime<Utc>) -> String {
    span_at(when, Span::Day)[..7].to_owned()
}

/// The day the loop's clock names, or the month above it, for a budget's
/// span: `YYYY-MM-DD` or `YYYY-MM`, as `span_at` names one. An empty span
/// is no span at all, which is no record of anything, and so nothing spent.
fn stamp_of(now: decision::Seconds, month: bool) -> String {
    let Some(when) = utc(now) else {
        return String::new();
    };
    let day = day(&when);
    if month { day[..7].to_owned() } else { day }
}

/// The day of the loop's own clock, as `read` names one: the gateway stamps
/// its records in UTC and the spans are cut in UTC. The loop's own turn
/// checks the clock before it reads any totals, so the empty span of a
/// clock outside chrono's range is never charged to a budget (see
/// `tick`'s budget read).
pub fn day_of(now: decision::Seconds) -> String {
    stamp_of(now, false)
}

/// The month of the loop's own clock, as `month` names one. See `day_of`.
pub fn month_of(now: decision::Seconds) -> String {
    stamp_of(now, true)
}

/// The loop's seconds as a UTC instant, when it has one.
fn utc(now: decision::Seconds) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(now, 0)
}

/// The day of `when`, as `span_at` names one: the shape a day budget's span
/// has (`YYYY-MM-DD`). A budget is a day or a month and never the hour
/// between (settings refuses a budget that is both), so nothing asks a spent
/// total for a span narrower than a day.
pub fn day(when: &DateTime<Utc>) -> String {
    span_at(when, Span::Day)
}

/// Whether `stamp` names the budget span `at`: the day (`YYYY-MM-DD`) or the
/// month above it (`YYYY-MM`). A span of none is no span of anything, so it
/// matches no record rather than every record of an empty prefix.
fn stamp_in_span(stamp: &str, at: &str) -> bool {
    !at.is_empty() && stamp.starts_with(at)
}

/// What a request whose usage the gateway could not read costs a budget:
/// about one agent turn's prompt. Its answer was cut off, said no usage or
/// was too long to read, and its tokens were spent all the same, so it is
/// not free (issue #1170). Or its answer did not begin in time: whether a
/// model spent tokens on it is not known, and it is counted as if one had.
pub const UNKNOWN_REQUEST_TOKENS: u64 = 32_768;

/// What the records say was spent, per factory and per pool, per day. A factory
/// and a pool can share a name (`settings::is_name` keeps nothing apart), so
/// the kind is part of the key: one's spending is never read as the other's.
/// It crosses the [`crate::tick::Ledger`] seam as part of [`crate::tick::Totals`].
#[derive(Clone, Debug, Default)]
pub struct Spending {
    /// The tokens counted, and the requests whose usage did not read.
    days: BTreeMap<(bool, String, String), (u64, u64)>,
    /// Tokens of reconciled gaps by day, spent by every factory and every
    /// pool: a lost record names no one, so each budget counts them.
    every: BTreeMap<String, u64>,
}

impl Spending {
    /// What `name` spent in the span `at`, as a pool when `as_pool`, else as
    /// a factory: the tokens counted, and [`UNKNOWN_REQUEST_TOKENS`] for each
    /// request whose usage did not read.
    pub fn of(&self, name: &str, as_pool: bool, at: &str) -> u64 {
        let (tokens, unknown) = self.counted(name, as_pool, at);
        tokens.saturating_add(unknown.saturating_mul(UNKNOWN_REQUEST_TOKENS))
    }

    /// How many of `name`'s requests in the span `at` had usage the gateway
    /// could not read, as a pool when `as_pool`.
    pub fn unknown(&self, name: &str, as_pool: bool, at: &str) -> u64 {
        self.counted(name, as_pool, at).1
    }

    fn counted(&self, name: &str, as_pool: bool, at: &str) -> (u64, u64) {
        let every = self
            .every
            .iter()
            .filter(|(day, _)| stamp_in_span(day, at))
            .fold(0u64, |t, (_, tokens)| t.saturating_add(*tokens));
        self.days
            .iter()
            .filter(|((pool, n, day), _)| *pool == as_pool && n == name && stamp_in_span(day, at))
            .fold((every, 0), |(t, u), (_, (tokens, unknown))| {
                (t.saturating_add(*tokens), u.saturating_add(*unknown))
            })
    }

    /// The tokens a person reconciled `gaps` with, each gap that overlaps
    /// the period from `start` on the day it began, or on `start`'s day
    /// when it began before.
    pub(crate) fn add_reconciled(&mut self, gaps: Vec<(Gap, u64)>, start: DateTime<Utc>) {
        for (gap, tokens) in gaps {
            if !overlaps(&gap, start) {
                continue;
            }
            let from = DateTime::parse_from_rfc3339(&gap.from)
                .map_or(start, |f| f.with_timezone(&Utc).max(start));
            let spent = self.every.entry(day(&from)).or_default();
            *spent = spent.saturating_add(tokens);
        }
    }

    /// `tokens` spent by `name` on `day`, and `unknown` requests whose usage
    /// did not read, as a pool when `as_pool`.
    pub fn add(&mut self, as_pool: bool, name: &str, day: String, tokens: u64, unknown: u64) {
        let spent = self
            .days
            .entry((as_pool, name.to_owned(), day))
            .or_default();
        spent.0 = spent.0.saturating_add(tokens);
        spent.1 = spent.1.saturating_add(unknown);
    }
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
            person: NO_PERSON.to_owned(),
            issue: None,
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
            timed: t.timed,
            rate_sum: t.rate_sum,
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

// --- The gate's `usage --json` ------------------------------------------------
//
// Pure, with the clock as an argument: `usage_db` is the thin layer that keeps
// the rows, and these say what a record adds to and what the answer is.

/// The spans of `usage.db`, the order a record's rows come in.
const SPANS: [Span; 3] = [Span::Minute, Span::Hour, Span::Day];

/// What the `span` column of `usage.db` holds.
pub fn span_name(span: Span) -> &'static str {
    match span {
        Span::Minute => "minute",
        Span::Hour => "hour",
        Span::Day => "day",
    }
}

/// The row of each span a record adds to, the person it is for, and the
/// issue it worked on. Tokens count when the answer ended, so a long stream
/// is not filed under its start. A person's record goes under their project,
/// so the key's `caller` is always the factory or millwright whose row it
/// is. The issue goes with the rows: a person's tokens count
/// toward their project and no ticket, so theirs carry none whatever a
/// header said (the gateway keeps one only for a caller that is not a
/// person, and this is the second place that keeps it that way).
pub fn rows_of(r: &Record) -> [(Span, Key, String, Option<u64>, Total); 3] {
    let issue = if r.project.is_some() { None } else { r.issue };
    let finished = r.finished();
    let mut total = Total {
        requests: 1,
        ..Total::default()
    };
    match r.tokens {
        Tokens::Counted(u) => {
            total.input = u.input;
            total.output = u.output;
            total.cached = u.cached.unwrap_or(0);
        }
        Tokens::Unknown { .. } => total.unknown = 1,
        Tokens::None => {}
    }
    if let Some(rate) = r.rate() {
        total.timed = 1;
        total.rate_sum = rate;
    }
    let (factory, person) = factory_and_person(&r.caller, r.project.as_deref());
    SPANS.map(|span| {
        let key = Key {
            at: span_at(&finished, span),
            caller: factory.clone(),
            pool: r.pool.clone(),
            model: model_name(r.model.as_deref()),
        };
        (span, key, person.clone(), issue, total)
    })
}

/// Where a call counts and whose it was: a person's goes under the project,
/// anyone else's under its own name.
fn factory_and_person(caller: &str, project: Option<&str>) -> (String, String) {
    match project {
        Some(p) => (p.to_owned(), caller.to_owned()),
        None => (caller.to_owned(), NO_PERSON.to_owned()),
    }
}

fn model_name(model: Option<&str>) -> String {
    match model {
        Some(m) if !m.is_empty() => m.to_owned(),
        _ => "-".to_owned(),
    }
}

/// A sum that stays a count: usage comes from a model server, and a wild
/// number there must not wrap a total or stop the read.
pub fn add(to: &mut Total, t: &Total) {
    to.requests = to.requests.saturating_add(t.requests);
    to.unknown = to.unknown.saturating_add(t.unknown);
    to.input = to.input.saturating_add(t.input);
    to.output = to.output.saturating_add(t.output);
    to.cached = to.cached.saturating_add(t.cached);
    to.timed = to.timed.saturating_add(t.timed);
    to.rate_sum = to.rate_sum.saturating_add(t.rate_sum);
}

/// What a run of whole lines adds up to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// By span name, key, person and issue.
    pub rows: BTreeMap<(&'static str, Key, String, Option<u64>), Total>,
    pub unreadable: u64,
    pub first_error: Option<String>,
}

impl Tally {
    /// One more thing that did not read, with what it said.
    pub fn missed(&mut self, at: u64, what: &str) {
        self.unreadable = self.unreadable.saturating_add(1);
        if self.first_error.is_none() {
            self.first_error = Some(bound(&format!("byte {at}: {what}")));
        }
    }
}

/// Total whole lines of the records file. `start` is where `lines` begins in
/// the file, which names a line that did not read: a call sees only its part
/// of the file, so it cannot number lines.
pub fn tally(lines: &[u8], start: u64) -> Tally {
    let mut t = Tally::default();
    let mut at = start;
    for line in lines.split_inclusive(|b| *b == b'\n') {
        let here = at;
        at += line.len() as u64;
        let text = line.trim_ascii();
        if text.is_empty() {
            continue;
        }
        match serde_json::from_slice::<Record>(text) {
            Ok(r) => {
                for (span, key, person, issue, total) in rows_of(&r) {
                    add(
                        t.rows
                            .entry((span_name(span), key, person, issue))
                            .or_default(),
                        &total,
                    );
                }
            }
            Err(e) => t.missed(here, &e.to_string()),
        }
    }
    t
}

/// The first `at` of each span still kept. Days are kept for ever.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub minute: String,
    pub hour: String,
}

/// Minutes for a day and hours for 400 days.
pub fn kept_from(now: DateTime<Utc>) -> Kept {
    Kept {
        minute: span_at(&(now - TimeDelta::days(1)), Span::Minute),
        hour: span_at(&(now - TimeDelta::days(400)), Span::Hour),
    }
}

/// The first `at` of each span the answer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub minute: String,
    pub hour: String,
    pub day: String,
    /// The first of the last 60 whole minutes, which leave out the one in
    /// progress.
    pub hour_of_minutes: String,
    /// The first day `by_issue` adds up: eight days counting the one in
    /// progress.
    pub day_of_issue: String,
}

/// The last five whole minutes and the one in progress, the last 24 hours and
/// the last 30 days, each counting the one in progress, the last 60 whole
/// minutes, and the last 8 days for the tokens by issue.
pub fn shown_from(now: DateTime<Utc>) -> Shown {
    Shown {
        hour_of_minutes: span_at(&(now - TimeDelta::minutes(60)), Span::Minute),
        minute: span_at(&(now - TimeDelta::minutes(5)), Span::Minute),
        hour: span_at(&(now - TimeDelta::hours(23)), Span::Hour),
        day: span_at(&(now - TimeDelta::days(29)), Span::Day),
        day_of_issue: span_at(&(now - TimeDelta::days(7)), Span::Day),
    }
}

/// The rows the answer is built from, as `usage.db` holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub minutes: Vec<Group>,
    pub hours: Vec<Group>,
    pub days: Vec<Group>,
}

/// `live.json`, as the gate read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Live {
    pub at: Option<String>,
    pub in_flight: Option<Vec<Flight>>,
}

/// The oldest `live.json` that still counts. The gateway writes it every 5
/// seconds, so this is several missed writes, not a slow one.
const LIVE_MAX_AGE_SECONDS: i64 = 30;

#[derive(Deserialize)]
struct LiveFile {
    at: DateTime<Utc>,
    in_flight: Vec<LiveRow>,
    /// Default: the file an older gateway left, until the new one writes
    /// after an upgrade, has none.
    #[serde(default)]
    seconds: Option<FileSeconds>,
    /// How the gateway's records writer is doing, in the gateway's own
    /// type. Default, as `seconds`.
    #[serde(default)]
    records: Option<Health>,
}

/// Whether `gap` reaches into the period from `start`. One whose end does
/// not read is doubt, and reaches it.
fn overlaps(gap: &Gap, start: DateTime<Utc>) -> bool {
    gap.to.as_deref().is_none_or(|to| {
        DateTime::parse_from_rfc3339(to).map_or(true, |to| to.with_timezone(&Utc) >= start)
    })
}

/// Whether the gateway's records can be trusted for a budget, by `live.json`
/// (`text`, from `path`) at `now`. The gateway writes it every second beside
/// its records, so one older than [`LIVE_MAX_AGE_SECONDS`] is a gateway that
/// stopped, or one that cannot write there, as on a full disk: then the
/// requests it answers may be in no record. One that says its writer is
/// failing has answered requests whose records are lost. Either way what the
/// records say is not all that was spent (issue #1257). No `live.json` at all
/// is a gateway that has not written one, or one older than the file, and
/// says nothing either way.
///
/// A gap in the records waiting to be reconciled, from `gaps` as
/// `gaps.jsonl` holds them (each with the tokens a person reconciled it
/// with, or none while it waits) or from `live.json`, that reaches into the
/// period from `from` holds it too, until a person reconciles the gap
/// (`industry usage reconcile`, issue #2170). One wholly before `from` does
/// not.
///
/// `seen` is the loop's own copy of the closed gaps waiting, kept in its
/// state: one the file no longer holds, deleted or mended away, or never
/// written, holds until the file shows it reconciled (issue #2211). An open
/// one in `seen` is the loop's latch: `live.json` said the records failed,
/// or went stale, from then, and a gap the gateway kept in memory only may
/// have gone with a restart. It holds until `live.json` is fresh and
/// trusts the records again and either `gaps` holds a gap that covers its
/// start, or the gateway that saw it still runs (it started no later) and has
/// written every gap line. A person reconciles it otherwise ([`latch`]).
///
/// `gaps` is None when there is no gaps file. Beside a `live.json` that
/// names its gateway's start that is a doubt: that gateway made the file
/// when it started, so it was deleted since. Otherwise it is no gaps, as
/// an older gateway made none.
pub fn records_trusted(
    text: Option<&str>,
    path: &Path,
    gaps: Option<&[(Gap, Option<u64>)]>,
    seen: &mut Vec<Gap>,
    from: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let missing = gaps.is_none();
    let gaps = gaps.unwrap_or_default();
    let parsed = text
        .map(|text| {
            serde_json::from_str::<LiveFile>(text).map_err(|e| format!("{}: {e}", path.display()))
        })
        .transpose();
    let file = parsed.as_ref().ok().and_then(Option::as_ref);
    if let Some(file) = file {
        latch(seen, file, gaps, now);
    }
    let live = file.map(|file| live_gaps(file, path, now)).transpose();
    let mut waiting: Vec<Gap> = gaps
        .iter()
        .filter(|(_, tokens)| tokens.is_none())
        .map(|(g, _)| g.clone())
        .collect();
    let add = |waiting: &mut Vec<Gap>, g: &Gap| {
        if !waiting.iter().any(|h| h.from == g.from && h.to == g.to) {
            waiting.push(g.clone());
        }
    };
    for g in live.as_ref().ok().into_iter().flatten().flatten() {
        add(&mut waiting, g);
    }
    // Kept before a live.json that does not trust the records is said, so
    // a gap seen then is not lost with it.
    keep_seen(seen, gaps, &waiting, from);
    if let Err(e) = &parsed {
        return Err(e.clone());
    }
    live?;
    if missing && file.is_some_and(|f| f.records.as_ref().is_some_and(|h| h.started.is_some())) {
        return Err(format!(
            "gaps.jsonl beside {} is missing, though the gateway made it when it started: \
             the budget is held until it is back",
            path.parent().unwrap_or(Path::new(".")).display()
        ));
    }
    if let Some(open) = seen.iter().find(|g| g.to.is_none()) {
        return Err(format!(
            "the gateway's records may miss requests from {from}, and gaps.jsonl holds no gap \
             for it: the budget is held until a person reconciles it (industry usage \
             reconcile --from {from} --tokens <n>)",
            from = open.from
        ));
    }
    for g in seen.iter() {
        add(&mut waiting, g);
    }
    let gaps = waiting;
    let held: Vec<String> = gaps
        .iter()
        .filter(|g| overlaps(g, from))
        .map(|g| {
            let lost = match (g.stopped, g.lost) {
                (true, 0) => "those held when the gateway stopped".to_owned(),
                (true, n) => format!("{n} and those held when the gateway stopped"),
                (false, n) => n.to_string(),
            };
            format!(
                "records lost from {} to {} ({lost})",
                g.from,
                g.to.as_deref().unwrap_or("now")
            )
        })
        .collect();
    match held.len() {
        0 => Ok(()),
        1 => Err(format!(
            "{}: the budget is held until the gap is reconciled",
            held[0]
        )),
        _ => Err(format!(
            "{}: the budget is held until the gaps are reconciled",
            held.join("; ")
        )),
    }
}

/// Keep in `seen` each closed gap of `waiting` that reaches into the period
/// from `start`, and let go of each that ended before it or that `file`
/// shows reconciled. An open gap is not kept: it may close with nothing
/// lost, which holds nothing.
fn keep_seen(
    seen: &mut Vec<Gap>,
    file: &[(Gap, Option<u64>)],
    waiting: &[Gap],
    start: DateTime<Utc>,
) {
    seen.retain(|g| {
        g.to.is_none()
            || overlaps(g, start)
                && !file
                    .iter()
                    .any(|(f, tokens)| tokens.is_some() && f.from == g.from)
    });
    for g in waiting {
        let reconciled = file
            .iter()
            .any(|(f, tokens)| tokens.is_some() && f.from == g.from && f.to == g.to);
        if g.to.is_some()
            && !reconciled
            && overlaps(g, start)
            && !seen.iter().any(|h| h.from == g.from && h.to == g.to)
        {
            seen.push(g.clone());
        }
    }
}

/// The gaps `live.json`'s `text` names, once it says the records can be
/// trusted otherwise.
fn live_gaps(file: &LiveFile, path: &Path, now: DateTime<Utc>) -> Result<Vec<Gap>, String> {
    let age = (now - file.at).num_seconds();
    if age.abs() > LIVE_MAX_AGE_SECONDS {
        return Err(format!(
            "{} is {age} s old: the gateway has stopped, or cannot write beside its \
             records, so its records may not hold every request",
            path.display()
        ));
    }
    let Some(records) = &file.records else {
        return Ok(Vec::new());
    };
    if let Some(failing) = &records.failing {
        return Err(format!(
            "the gateway cannot write its records since {}: {failing}; {} held and {} lost",
            records.since.as_deref().unwrap_or("an unknown time"),
            records.held,
            records.lost
        ));
    }
    Ok(records.gaps.clone())
}

/// Set or lift the loop's latch in `seen` by `live.json` (`file`) and the
/// gaps file (`gaps`) at `now`. It is set while the file says the records
/// fail, from their `since`, or while it is stale, from the earlier of its
/// `at` and that `since`: the gateway's own stamps, so its start compares
/// on one clock. One set keeps its start. It lifts once the file is fresh
/// and does not say they fail, and either a gap of `gaps`, waiting or
/// reconciled, covers its start (began by then and did not end before), or
/// the gateway's writer started no later than it and has no gap line left
/// to write. A gap that began later is another failure, and says nothing
/// of the records from the latch's start to it. A stale latch starts at
/// the file's `at`, before any gap the next gateway closes for the old one,
/// so it waits for a person. A gap that closed with none
/// lost is not among `gaps`, and the gateway that wrote it vouches for it.
fn latch(seen: &mut Vec<Gap>, file: &LiveFile, gaps: &[(Gap, Option<u64>)], now: DateTime<Utc>) {
    let health = file.records.as_ref();
    let fresh = (now - file.at).num_seconds().abs() <= LIVE_MAX_AGE_SECONDS;
    let failing = health.and_then(|h| h.failing.as_ref().and(h.since.as_deref()));
    let open = seen.iter().position(|g| g.to.is_none());
    if !fresh || health.is_some_and(|h| h.failing.is_some()) {
        if open.is_none() {
            let at = file.at;
            let since = failing.and_then(utc_of);
            let from = match since {
                Some(since) if fresh => since,
                Some(since) => since.min(at),
                None => at,
            };
            seen.push(Gap {
                from: stamp(from),
                to: None,
                lost: 0,
                stopped: false,
            });
        }
        return;
    }
    let Some(i) = open else {
        return;
    };
    let Some(from) = utc_of(&seen[i].from) else {
        return;
    };
    let in_file = gaps
        .iter()
        .any(|(g, _)| utc_of(&g.from).is_some_and(|f| f <= from) && overlaps(g, from));
    let same_run = health.is_some_and(|h| {
        h.unsaved == 0
            && h.started
                .as_deref()
                .and_then(utc_of)
                .is_some_and(|s| s <= from)
    });
    if in_file || same_run {
        seen.remove(i);
    }
}

/// A stamp of the gateway's, read.
fn utc_of(stamp: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

#[derive(Deserialize)]
struct FileSeconds {
    end: DateTime<Utc>,
    rows: Vec<FileSecondsRow>,
}

#[derive(Deserialize)]
struct FileSecondsRow {
    caller: String,
    #[serde(default)]
    project: Option<String>,
    pool: String,
    #[serde(default)]
    model: Option<String>,
    tokens: Vec<u64>,
}

/// The line of `live --json` for `text`, what `live.json` holds, at `now`.
/// A row of the wrong length is a gateway that does not agree, so the whole
/// is not known rather than drawn wrong.
pub fn live_line(text: Option<&str>, now: DateTime<Utc>) -> LiveLine {
    let file = text.and_then(|t| serde_json::from_str::<LiveFile>(t).ok());
    let live_at = file.as_ref().map(|f| stamp(f.at));
    let seconds = file
        .filter(|f| (now - f.at).abs() <= TimeDelta::seconds(LIVE_MAX_AGE_SECONDS))
        .and_then(|f| f.seconds)
        .filter(|s| s.rows.iter().all(|r| r.tokens.len() == LIVE_SECONDS))
        .map(|s| Seconds {
            end: stamp(s.end),
            rows: s
                .rows
                .into_iter()
                .map(|r| {
                    let (factory, person) = factory_and_person(&r.caller, r.project.as_deref());
                    SecondsRow {
                        factory,
                        person,
                        pool: r.pool,
                        model: model_name(r.model.as_deref()),
                        tokens: r.tokens,
                    }
                })
                .collect(),
        });
    LiveLine {
        at: stamp(now),
        live_at,
        in_flight: read_live(text, now).in_flight,
        seconds,
    }
}

#[derive(Deserialize)]
struct LiveRow {
    caller: String,
    #[serde(default)]
    project: Option<String>,
    pool: String,
    #[serde(default)]
    model: Option<String>,
    requests: u64,
}

/// What `live.json` says at `now`, of every caller it names. The gate decides
/// here whether it is too old to show, in its own frame, so the page cannot
/// flicker with its poll. The age is measured both ways: a stamp far ahead of
/// the clock is no fresher than one far behind it.
///
/// The rows are not narrowed to one factory: the gateway's live file is the
/// mesh's, and `live --json` prints the same rows for whoever asks. What the
/// gate scopes to the factory the request named is the *totals* it answers
/// with, which is the setting the request is about (`usage_db::answer_at`).
pub fn read_live(text: Option<&str>, now: DateTime<Utc>) -> Live {
    let Some(file) = text.and_then(|t| serde_json::from_str::<LiveFile>(t).ok()) else {
        return Live {
            at: None,
            in_flight: None,
        };
    };
    let fresh = (now - file.at).abs() <= TimeDelta::seconds(LIVE_MAX_AGE_SECONDS);
    Live {
        at: Some(stamp(file.at)),
        in_flight: fresh.then(|| {
            file.in_flight
                .into_iter()
                .map(|r| {
                    let (factory, person) = factory_and_person(&r.caller, r.project.as_deref());
                    Flight {
                        factory,
                        person,
                        pool: r.pool,
                        model: model_name(r.model.as_deref()),
                        requests: r.requests,
                    }
                })
                .collect()
        }),
    }
}

fn stamp(when: DateTime<Utc>) -> String {
    when.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The answer at `now`. A row outside its span's window is left out, and that
/// includes a row ahead of the clock.
/// The answer of one factory named `factory`, which is what `answer_at` gives
/// the caller that asked for it.
pub fn answer(
    now: DateTime<Utc>,
    live: Live,
    behind_bytes: u64,
    stored: &Stored,
    unreadable: u64,
    first_error: Option<String>,
    factory: &str,
) -> Answer {
    let shown = shown_from(now);
    let within = |rows: &[Group], from: &str, span: Span| -> Vec<Group> {
        let to = span_at(&now, span);
        rows.iter()
            .filter(|g| g.at.as_str() >= from && g.at <= to)
            .cloned()
            .collect()
    };
    Answer {
        at: stamp(now),
        live_at: live.at,
        behind_bytes,
        in_flight: live.in_flight,
        last_5m: added_up(&within(&stored.minutes, &shown.minute, Span::Minute)),
        last_60m: added_up(
            &stored
                .minutes
                .iter()
                .filter(|g| {
                    g.at.as_str() >= shown.hour_of_minutes.as_str()
                        && g.at < span_at(&now, Span::Minute)
                })
                .cloned()
                .collect::<Vec<_>>(),
        ),
        minutes: within(&stored.minutes, &shown.minute, Span::Minute),
        hours: within(&stored.hours, &shown.hour, Span::Hour),
        days: within(&stored.days, &shown.day, Span::Day),
        by_issue: by_issue(
            &stored.days,
            &shown.day_of_issue,
            &span_at(&now, Span::Day),
            factory,
        ),
        unreadable,
        first_error,
    }
}

/// The day rows' tokens by issue, over the days from `from` to `to` inclusive,
/// under `factory`'s name. Only `factory`'s own rows count: a person's work
/// names no ticket (their rows carry no issue whatever the record said), a row
/// of no issue belongs to no ticket, and a row of another factory is not this
/// one's, so none of them makes a key.
fn by_issue(
    days: &[Group],
    from: &str,
    to: &str,
    factory: &str,
) -> BTreeMap<String, BTreeMap<u64, IssueTokens>> {
    let mut out: BTreeMap<String, BTreeMap<u64, IssueTokens>> = BTreeMap::new();
    for g in days {
        let (Some(issue), NO_PERSON) = (g.issue, g.person.as_str()) else {
            continue;
        };
        if g.factory != factory {
            continue;
        }
        if g.at.as_str() < from || g.at.as_str() > to {
            continue;
        }
        let row = out
            .entry(factory.to_owned())
            .or_default()
            .entry(issue)
            .or_default();
        row.input = row.input.saturating_add(g.input);
        row.output = row.output.saturating_add(g.output);
    }
    out
}

fn added_up(rows: &[Group]) -> Vec<Flow> {
    let mut sums: BTreeMap<(&str, &str, &str, &str), Total> = BTreeMap::new();
    for g in rows {
        add(
            sums.entry((&g.factory, &g.person, &g.pool, &g.model))
                .or_default(),
            &Total {
                requests: g.requests,
                unknown: g.unknown,
                input: g.input,
                output: g.output,
                cached: g.cached,
                timed: g.timed,
                rate_sum: g.rate_sum,
            },
        );
    }
    sums.into_iter()
        .map(|((factory, person, pool, model), t)| Flow {
            factory: factory.to_owned(),
            person: person.to_owned(),
            pool: pool.to_owned(),
            model: model.to_owned(),
            requests: t.requests,
            unknown: t.unknown,
            input: t.input,
            output: t.output,
            cached: t.cached,
            timed: t.timed,
            rate_sum: t.rate_sum,
        })
        .collect()
}

/// The records file: `[gateway] records`, or else the path the gateway's unit
/// names, `gateway/records.jsonl` under industry's state directory. The gate's
/// `--state` is the loop's own directory, one level inside that one. No
/// answer here is a broken setup, not an idle mesh.
pub fn records_path(setting: Option<&Path>, state: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = setting {
        return Ok(path.to_path_buf());
    }
    let state = state.ok_or("no [gateway] records, and the gate has no --state")?;
    match state.parent() {
        Some(all) if !all.as_os_str().is_empty() => Ok(all.join("gateway/records.jsonl")),
        _ => Err(format!(
            "{}: no state directory above it to hold the gateway's",
            state.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// Gives `good`, then fails every read after it.
    struct FailsAfter(std::io::Cursor<Vec<u8>>);

    impl Read for FailsAfter {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => Err(std::io::Error::other("disk gone")),
                n => Ok(n),
            }
        }
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 17, 13, 30, 0).unwrap()
    }

    /// One counted request of the hour of `now`, as the gateway writes it.
    fn line() -> String {
        let r = Record {
            time: now() - TimeDelta::minutes(10),
            caller: "tehas".into(),
            project: None,
            issue: None,
            pool: "main".into(),
            model: Some("m".into()),
            status: 200,
            stream: false,
            tokens: Tokens::Counted(gateway::usage::Usage {
                input: 1,
                output: 1,
                cached: None,
            }),
            ended: None,
        };
        format!("{}\n", serde_json::to_string(&r).unwrap())
    }

    #[test]
    fn a_read_that_fails_after_some_lines_gives_no_totals() {
        let good = line().repeat(2);
        let reader = FailsAfter(std::io::Cursor::new(good.clone().into_bytes()));
        let e = totals_read(lines_of(reader, "records.jsonl".into()), now()).unwrap_err();
        assert!(e.contains("records.jsonl"), "{e}");
        assert!(e.contains(&format!("byte {}", good.len())), "{e}");
        assert!(e.contains("disk gone"), "{e}");
    }

    #[test]
    fn a_read_that_ends_gives_its_totals() {
        let reader = std::io::Cursor::new(line().repeat(2).into_bytes());
        let t = totals_read(lines_of(reader, "records.jsonl".into()), now()).unwrap();
        assert_eq!(t.unreadable, 0, "{t:?}");
        assert_eq!(t.day_totals.iter().map(|g| g.requests).sum::<u64>(), 2);
    }
}
