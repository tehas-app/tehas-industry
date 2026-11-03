//! The gateway's token totals (spec, "The model gateway", Counting), for
//! `industry status` and for the gate's `usage --json`. The gateway writes the
//! records and totals them; industry only reads the file and asks for those
//! totals, so it calls the gateway nothing and works while it runs.
//!
//! A line that does not parse is counted as unreadable, and a request whose
//! usage the gateway could not read is counted as unknown. Neither is zero:
//! a total of 0 tokens means every request said how many it used.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use gateway::records::{Key, Record, Span, Tokens, Total, span_at};
use serde::{Deserialize, Serialize};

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
    /// The minute, the hour or the day, UTC.
    pub at: String,
    pub factory: String,
    /// The person whose local work it was, or [`NO_PERSON`] for the
    /// factory's own (spec `2026-11-02-developer-callers.md`, "Totals").
    pub person: String,
    pub pool: String,
    /// The model, or "-" when the record has none.
    pub model: String,
    pub requests: u64,
    /// Requests whose usage could not be read, kept apart from zero.
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Requests whose speed is known: streamed and counted.
    pub timed: u64,
    /// Those requests' output tokens per second added up, in thousandths,
    /// so a reader can take the mean per request.
    pub rate_sum: u64,
}

/// The `person` of a row that is a factory's own, or millwright's, or the
/// concierge's.
pub const NO_PERSON: &str = "-";

/// Read the gateway's records in `path`, and the files rotated from it
/// today, and total them for the day and the hour of `now`: both sections are
/// the totals of one read at one instant. The files are read line by line
/// and only the records of the day are kept, so no file size is too large. A
/// file rotated before today holds nothing of today: a record is written
/// after its own time.
pub fn read(path: &Path, now: DateTime<Utc>) -> Result<Totals, String> {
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
        opened.push(file);
    }
    // Line numbers in `first_error` count through the files, oldest first.
    Ok(totals_from(opened.into_iter().flat_map(lines_of), now))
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

/// What the records say was spent, per factory and per pool, per day. A factory
/// and a pool can share a name (`settings::is_name` keeps nothing apart), so
/// the kind is part of the key: one's spending is never read as the other's.
#[derive(Debug, Default)]
pub struct Spending {
    days: BTreeMap<(bool, String, String), u64>,
}

impl Spending {
    /// What `name` spent in the span `at`, as a pool when `as_pool`, else as
    /// a factory.
    pub fn of(&self, name: &str, as_pool: bool, at: &str) -> u64 {
        self.days
            .iter()
            .filter(|((pool, n, day), _)| *pool == as_pool && n == name && stamp_in_span(day, at))
            .fold(0, |spent, (_, tokens)| spent.saturating_add(*tokens))
    }

    /// `tokens` spent by `name` on `day`, as a pool when `as_pool`.
    pub fn add(&mut self, as_pool: bool, name: &str, day: String, tokens: u64) {
        let spent = self
            .days
            .entry((as_pool, name.to_owned(), day))
            .or_default();
        *spent = spent.saturating_add(tokens);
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

/// The row of each span a record adds to, and the person it is for. Tokens
/// count when the answer ended, so a long stream is not filed under its
/// start. A person's record goes under their project, so the key's `caller`
/// is always the factory, millwright or the concierge whose row it is.
pub fn rows_of(r: &Record) -> [(Span, Key, String, Total); 3] {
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
        Tokens::Unknown => total.unknown = 1,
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
        (span, key, person.clone(), total)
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
    /// By span name, key and person.
    pub rows: BTreeMap<(&'static str, Key, String), Total>,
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
                for (span, key, person, total) in rows_of(&r) {
                    add(
                        t.rows.entry((span_name(span), key, person)).or_default(),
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
}

/// The last five whole minutes and the one in progress, the last 24 hours and
/// the last 30 days, each counting the one in progress, and the last 60 whole
/// minutes.
pub fn shown_from(now: DateTime<Utc>) -> Shown {
    Shown {
        hour_of_minutes: span_at(&(now - TimeDelta::minutes(60)), Span::Minute),
        minute: span_at(&(now - TimeDelta::minutes(5)), Span::Minute),
        hour: span_at(&(now - TimeDelta::hours(23)), Span::Hour),
        day: span_at(&(now - TimeDelta::days(29)), Span::Day),
    }
}

/// The rows the answer is built from, as `usage.db` holds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub minutes: Vec<Group>,
    pub hours: Vec<Group>,
    pub days: Vec<Group>,
}

/// Requests open at one moment, as `live.json` said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Flight {
    pub factory: String,
    pub person: String,
    pub pool: String,
    pub model: String,
    pub requests: u64,
}

/// The last minutes of one factory, pool and model, added up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Flow {
    pub factory: String,
    pub person: String,
    pub pool: String,
    pub model: String,
    pub requests: u64,
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    pub timed: u64,
    pub rate_sum: u64,
}

/// What `usage --json` prints. Foreman is built from this shape on its own:
/// see `docs/specs/2026-11-01-token-dashboard.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub at: String,
    /// When the gateway last said what was in flight, if that read.
    pub live_at: Option<String>,
    /// Bytes of the records file not yet in the totals.
    pub behind_bytes: u64,
    /// `None` when it is not known, which is not the same as nothing.
    pub in_flight: Option<Vec<Flight>>,
    pub last_5m: Vec<Flow>,
    /// The last 60 whole minutes added up, leaving out the one in progress,
    /// so the total moves once a minute.
    pub last_60m: Vec<Flow>,
    /// The same minutes as `last_5m` one by one.
    pub minutes: Vec<Group>,
    pub hours: Vec<Group>,
    pub days: Vec<Group>,
    pub unreadable: u64,
    pub first_error: Option<String>,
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
    /// An older gateway writes none.
    #[serde(default)]
    seconds: Option<FileSeconds>,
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

/// How many seconds a line of `live --json` holds, the last for `end`.
pub const LIVE_SECONDS: usize = 300;

/// One factory, person, pool and model's tokens a second.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SecondsRow {
    pub factory: String,
    pub person: String,
    pub pool: String,
    pub model: String,
    pub tokens: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Seconds {
    pub end: String,
    pub rows: Vec<SecondsRow>,
}

/// One line of `live --json`: see `docs/specs/2026-11-03-live-token-line.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LiveLine {
    pub at: String,
    pub live_at: Option<String>,
    /// What is in flight, as in `usage --json`, so the page's count and
    /// rate move every second.
    pub in_flight: Option<Vec<Flight>>,
    /// `None` when it is not known, as for `in_flight`.
    pub seconds: Option<Seconds>,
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

/// What `live.json` says at `now`. The gate decides here whether it is too old
/// to show, in its own frame, so the page cannot flicker with its poll. The
/// age is measured both ways: a stamp far ahead of the clock is no fresher
/// than one far behind it.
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
pub fn answer(
    now: DateTime<Utc>,
    live: Live,
    behind_bytes: u64,
    stored: &Stored,
    unreadable: u64,
    first_error: Option<String>,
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
        unreadable,
        first_error,
    }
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
