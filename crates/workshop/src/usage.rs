//! The token panel of the landing page, drawn from what the gate's
//! `usage --json` printed last.
//!
//! The panel is drawn here and only here: the first page holds it, and
//! `/usage.json` carries the same drawing for the page's script to swap in.
//! So there is one place that adds up, words a state and escapes, and it can
//! be tested without a browser.
//!
//! Names come from the records file and go through `escape`. The page's
//! policy refuses inline styles, so geometry is SVG attributes and colour is
//! a class.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::pages::escape;

/// How many models hold a colour. The theme's stage colours carry no more
/// that can be told apart; see the note on `.m1` in `chat.css`.
pub const SLOTS: usize = 6;
/// Past this many seconds the numbers are marked with their age.
pub const OLD_SECONDS: i64 = 120;
const HOURS: i64 = 24;
const DAYS: i64 = 30;
/// A model's name when its records have none, as `usage::Group` keeps it.
const NO_MODEL: &str = "-";

impl Row {
    /// Someone's work on their own machine, not a factory's (spec
    /// `2026-11-02-developer-callers.md`).
    fn local(&self) -> bool {
        !self.person.is_empty() && self.person != "-"
    }
}

/// One row of `last_5m`, `hours` or `days`.
#[derive(Clone, Debug, Deserialize)]
pub struct Row {
    /// The bucket; `last_5m` has none.
    #[serde(default)]
    pub at: String,
    /// The person whose local work it is, or "-" for the factory's own. An
    /// older gate has none, which is the factory's own too.
    #[serde(default)]
    pub person: String,
    pub model: String,
    pub requests: u64,
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Requests whose speed is known. An older gate has none.
    #[serde(default)]
    pub timed: u64,
    /// Their output tokens per second added up, in thousandths.
    #[serde(default)]
    pub rate_sum: u64,
}

/// One row of `in_flight`.
#[derive(Clone, Debug, Deserialize)]
pub struct Flight {
    pub model: String,
    pub requests: u64,
}

/// What `usage --json` prints. Factory and pool are in every row and stay in
/// the kept answer; the panel adds up by model.
#[derive(Clone, Debug, Deserialize)]
pub struct Usage {
    pub at: DateTime<Utc>,
    pub behind_bytes: u64,
    /// None when it is not known, which is not the same as empty.
    pub in_flight: Option<Vec<Flight>>,
    pub last_5m: Vec<Row>,
    /// The last 60 whole minutes added up. An older gate has none.
    #[serde(default)]
    pub last_60m: Option<Vec<Row>>,
    /// The same minutes one by one. An older gate has none, and then the
    /// page draws no tokens per second.
    #[serde(default)]
    pub minutes: Vec<Row>,
    pub hours: Vec<Row>,
    pub days: Vec<Row>,
    pub unreadable: u64,
    pub first_error: Option<String>,
}

impl Usage {
    /// `v` as an answer of the gate, or why it is not one. An answer that
    /// half reads is refused, so a part of it cannot show as nothing.
    pub fn read(v: &Value) -> Result<Usage, String> {
        if !v.is_object() {
            return Err("the gate's usage is not an object".to_owned());
        }
        let u = Usage::deserialize(v).map_err(|e| format!("the gate's usage: {e}"))?;
        // The slots are counted back from `at`, and that must not panic.
        if u.at.checked_sub_signed(Duration::days(DAYS)).is_none() {
            return Err("the gate's usage has a time out of range".to_owned());
        }
        for r in &u.hours {
            NaiveDateTime::parse_from_str(&format!("{}:00", r.at), "%Y-%m-%dT%H:%M")
                .map_err(|_| format!("the gate's usage: {:?} is not an hour", r.at))?;
        }
        for r in &u.minutes {
            NaiveDateTime::parse_from_str(&r.at, "%Y-%m-%dT%H:%M")
                .map_err(|_| format!("the gate's usage: {:?} is not a minute", r.at))?;
        }
        for r in &u.days {
            NaiveDate::parse_from_str(&r.at, "%Y-%m-%d")
                .map_err(|_| format!("the gate's usage: {:?} is not a day", r.at))?;
        }
        Ok(u)
    }
}

/// `v`, an answer of the gate, as one factory may see it: the rows of
/// `factory` only, and no `first_error`, whose text can come from any line of
/// the records. The count in `unreadable` stays, and a null `in_flight` stays
/// null, since "not known" is not "none". On the JSON because a drawn row has
/// no factory, and before drawing so a mistake there cannot leak a row.
///
/// `by_issue` is narrowed too, down to the one row of `factory`: leaving the
/// whole map in would keep every other factory's tokens in the value a
/// factory's page is drawn from. `achievements::read_tokens` reads what is
/// left, so it is the object of issue numbers and nothing else: `{"101":
/// {"input": 1200, "output": 300}}`.
pub fn narrow(v: &Value, factory: &str) -> Value {
    let mut out = v.clone();
    for key in [
        "in_flight",
        "last_5m",
        "last_60m",
        "minutes",
        "hours",
        "days",
    ] {
        if let Some(rows) = out.get_mut(key).and_then(Value::as_array_mut) {
            rows.retain(|r| r["factory"] == factory);
        }
    }
    if let Some(by) = out.get_mut("by_issue").and_then(Value::as_object_mut) {
        let rows = by.remove(factory).unwrap_or_else(|| json!({}));
        *by = rows.as_object().cloned().unwrap_or_default();
    }
    if let Some(o) = out.as_object_mut() {
        o.remove("first_error");
    }
    out
}

/// How many seconds the line holds, as the gate's `live --json` gives them.
pub const LIVE_SECONDS: usize = 300;

/// One row of a `live --json` line's seconds: a factory, person, pool and
/// model's output tokens a second, the last for `Seconds::end`.
#[derive(Clone, Debug, Deserialize)]
pub struct SecondsRow {
    pub factory: String,
    pub model: String,
    pub tokens: Vec<u64>,
}

/// The `seconds` of a `live --json` line.
#[derive(Clone, Debug, Deserialize)]
pub struct Seconds {
    pub end: DateTime<Utc>,
    pub rows: Vec<SecondsRow>,
}

/// One row of a `live --json` line's `in_flight`.
#[derive(Clone, Debug, Deserialize)]
pub struct LiveFlight {
    pub factory: String,
    pub model: String,
    pub requests: u64,
}

/// A line of the gate's `live --json`: the last seconds and what is in
/// flight, each `None` when the gate says it is not known. An older gate
/// sends no `in_flight`, which is not known too.
#[derive(Clone, Debug, Default)]
pub struct Live {
    pub seconds: Option<Seconds>,
    pub in_flight: Option<Vec<LiveFlight>>,
}

impl Live {
    /// `line`, a line of `live --json`, or why it is not one: a line that
    /// does not read, or a row of the wrong length.
    pub fn read(line: &Value) -> Result<Live, String> {
        let seconds = line
            .get("seconds")
            .ok_or("the gate's live line has no seconds")?;
        let seconds = if seconds.is_null() {
            None
        } else {
            let s =
                Seconds::deserialize(seconds).map_err(|e| format!("the gate's live line: {e}"))?;
            if s.rows.iter().any(|r| r.tokens.len() != LIVE_SECONDS) {
                return Err(format!(
                    "the gate's live line: a row is not {LIVE_SECONDS} seconds"
                ));
            }
            Some(s)
        };
        let in_flight = match line.get("in_flight") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                Vec::<LiveFlight>::deserialize(v)
                    .map_err(|e| format!("the gate's live line: {e}"))?,
            ),
        };
        Ok(Live { seconds, in_flight })
    }

    /// The rows of `factory` only.
    pub fn only(&self, factory: &str) -> Live {
        Live {
            seconds: self.seconds.as_ref().map(|s| Seconds {
                end: s.end,
                rows: s
                    .rows
                    .iter()
                    .filter(|r| r.factory == factory)
                    .cloned()
                    .collect(),
            }),
            in_flight: self
                .in_flight
                .as_ref()
                .map(|f| f.iter().filter(|r| r.factory == factory).cloned().collect()),
        }
    }
}

impl Seconds {
    /// All models added up, a number a second.
    fn line(&self) -> Vec<u64> {
        let mut out = vec![0u64; LIVE_SECONDS];
        for r in &self.rows {
            for (o, n) in out.iter_mut().zip(&r.tokens) {
                *o = o.saturating_add(*n);
            }
        }
        out
    }
}

/// Which model holds which colour. Kept between reads and restarts: a
/// colour follows its model, not its rank.
pub type Book = [Option<String>; SLOTS];

pub fn slot_of(book: &Book, model: &str) -> Option<usize> {
    book.iter().position(|m| m.as_deref() == Some(model))
}

/// The biggest `SLOTS` of `sized`, biggest first, ties by name.
fn biggest<'a>(sized: impl IntoIterator<Item = (&'a str, u64, u64)>) -> Vec<&'a str> {
    let mut all: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for (model, size, requests) in sized {
        let e = all.entry(model).or_default();
        e.0 = e.0.saturating_add(size);
        e.1 = e.1.saturating_add(requests);
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(model, (size, requests))| (Reverse(*size), Reverse(*requests), *model));
    all.into_iter().take(SLOTS).map(|(m, _)| m).collect()
}

/// A model with no tokens in the span is not shown, so it takes no colour.
fn biggest_rows(rows: &[Row]) -> Vec<&str> {
    biggest(
        rows.iter()
            .filter(|r| tokens(r) > 0)
            .map(|r| (r.model.as_str(), tokens(r), r.requests)),
    )
}

/// Gives a colour to each model the panel shows that has none: a free slot,
/// or else one whose model is not shown any more. Nobody shown ever moves.
/// With more models shown than slots, those asked for last go without and
/// are drawn as `other`.
pub fn keep_colours(book: &mut Book, u: &Usage) {
    let flights = u.in_flight.as_deref().unwrap_or(&[]);
    let mut shown = biggest_rows(&u.hours);
    shown.extend(biggest_rows(&u.days));
    shown.extend(biggest_rows(&u.last_5m));
    shown.extend(biggest_rows(&u.minutes));
    shown.extend(biggest(
        flights
            .iter()
            .map(|f| (f.model.as_str(), f.requests, f.requests)),
    ));
    for model in &shown {
        if slot_of(book, model).is_some() {
            continue;
        }
        let free = book.iter().position(Option::is_none).or_else(|| {
            book.iter()
                .position(|m| m.as_deref().is_none_or(|m| !shown.contains(&m)))
        });
        if let Some(i) = free {
            book[i] = Some((*model).to_owned());
        }
    }
}

/// What the panel has to draw.
pub enum Panel<'a> {
    /// The gate has not been asked yet.
    Unread,
    /// The gate was asked and gave no answer that reads, and none was kept.
    Unavailable,
    Read {
        usage: &'a Usage,
        book: &'a Book,
        /// Seconds since the answer was read, by the server's clock.
        age: i64,
        /// Whether the last time the gate was asked it gave no answer.
        failed: bool,
        /// The last seconds, when a fresh line of them is kept.
        live: Option<&'a Live>,
    },
}

/// `1,234,567`. Crate-visible because the achievements panel prints the same
/// counts of the same gate rows, and two panels of one page must not round a
/// number two ways.
pub(crate) fn full(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A number for an axis or a headline: in full below 10,000, short above.
pub fn compact(n: u64) -> String {
    let short = |div: f64, unit: &str| {
        let v = n as f64 / div;
        let text = if v < 100.0 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        };
        format!("{}{unit}", text.trim_end_matches(".0"))
    };
    match n {
        0..=9_999 => full(n),
        10_000..=999_999 => short(1e3, "K"),
        1_000_000..=999_999_999 => short(1e6, "M"),
        _ => short(1e9, "B"),
    }
}

pub(crate) fn plural(n: u64, one: &str) -> String {
    format!("{} {one}{}", full(n), if n == 1 { "" } else { "s" })
}

fn tokens(r: &Row) -> u64 {
    r.input.saturating_add(r.output)
}

/// A sum that a nonsense count cannot make panic.
fn total(numbers: impl Iterator<Item = u64>) -> u64 {
    numbers.fold(0, u64::saturating_add)
}

/// `1 min ago` and the like, for a person.
pub(crate) fn ago(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..=119 => format!("{s} s ago"),
        120..=7199 => format!("{} min ago", s / 60),
        7200..=172_799 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// How a model is called on the page, escaped.
fn called(model: &str) -> String {
    if model == NO_MODEL {
        "no model".to_owned()
    } else {
        escape(model)
    }
}

fn swatch(slot: Option<usize>) -> String {
    format!("<i class=\"swatch {}\"></i>", class(slot))
}

/// The class of a slot: `m1` to `m6`, and `m0` for `other`.
fn class(slot: Option<usize>) -> String {
    format!("m{}", slot.map_or(0, |i| i + 1))
}

/// A model's rows in one bucket, added up.
#[derive(Clone, Copy, Default)]
struct Sum {
    requests: u64,
    unknown: u64,
    input: u64,
    output: u64,
    cached: u64,
    timed: u64,
    rate_sum: u64,
}

impl From<&Row> for Sum {
    fn from(r: &Row) -> Sum {
        Sum {
            requests: r.requests,
            unknown: r.unknown,
            input: r.input,
            output: r.output,
            cached: r.cached,
            timed: r.timed,
            rate_sum: r.rate_sum,
        }
    }
}

impl Sum {
    fn add(&mut self, o: Sum) {
        self.requests = self.requests.saturating_add(o.requests);
        self.unknown = self.unknown.saturating_add(o.unknown);
        self.input = self.input.saturating_add(o.input);
        self.output = self.output.saturating_add(o.output);
        self.cached = self.cached.saturating_add(o.cached);
        self.timed = self.timed.saturating_add(o.timed);
        self.rate_sum = self.rate_sum.saturating_add(o.rate_sum);
    }

    fn tokens(self) -> u64 {
        self.input.saturating_add(self.output)
    }

    /// The share of input that came from the cache, `67%`, or None with no
    /// input to share.
    fn hits(self) -> Option<String> {
        (self.input > 0).then(|| {
            let cached = self.cached.min(self.input) as f64;
            format!("{:.0}%", 100.0 * cached / self.input as f64)
        })
    }

    /// The mean output speed of a request, `42.5`, or None when no request
    /// had one. A mean of requests, not the tokens over the hour: a slow
    /// request weighs as much as a fast one.
    /// The mean output speed of a request, tokens per second.
    fn rate(self) -> Option<f64> {
        (self.timed > 0).then(|| self.rate_sum as f64 / self.timed as f64 / 1000.0)
    }

    fn speed(self) -> Option<String> {
        self.rate().map(|v| {
            if v < 100.0 {
                format!("{v:.1}")
            } else {
                full(v.round() as u64)
            }
        })
    }

    /// `n` over the requests whose usage is known: an unknown one has
    /// tokens, just not counted ones.
    fn per_request(self, n: u64) -> String {
        match self.requests.saturating_sub(self.unknown) {
            0 => "-".to_owned(),
            counted => full(n / counted),
        }
    }
}

/// One bar: a slot of the span, and what it holds.
struct Bar {
    key: String,
    when: String,
    tick: Option<String>,
    models: BTreeMap<String, Sum>,
    /// The tokens of each person's local work in it, already in `models`.
    people: BTreeMap<String, u64>,
    /// Whether its numbers are tokens per second rather than tokens.
    per_second: bool,
}

impl Bar {
    fn tokens(&self) -> u64 {
        total(self.models.values().map(|s| s.tokens()))
    }

    /// What `<title>`, the page's detail and a screen reader say of it.
    /// Escaped, and by real name: `other` is only how the bar is drawn.
    fn detail(&self) -> String {
        let mut models: Vec<_> = self.models.iter().collect();
        models.sort_by_key(|(name, s)| (Reverse(s.tokens()), name.as_str()));
        let mut out = self.when.clone();
        if self.per_second {
            for (name, s) in models {
                let _ = write!(out, "\n{}: {} tokens/s", called(name), full(s.tokens()));
            }
            return out;
        }
        for (name, s) in models {
            let _ = write!(
                out,
                "\n{}: {} tokens, {} input{}, {} output, {}{}{}",
                called(name),
                full(s.tokens()),
                full(s.input),
                match s.hits() {
                    Some(hits) if s.cached > 0 => format!(" ({} cached, {hits})", full(s.cached)),
                    _ => String::new(),
                },
                full(s.output),
                plural(s.requests, "request"),
                if s.unknown > 0 {
                    format!(", {} unknown", full(s.unknown))
                } else {
                    String::new()
                },
                s.speed()
                    .map_or_else(String::new, |v| format!(", {v} tokens/s a request")),
            );
        }
        for (person, tokens) in &self.people {
            let _ = write!(
                out,
                "\nof which local work, {}: {} tokens",
                escape(person),
                full(*tokens)
            );
        }
        out
    }
}

/// The span's bars, oldest first, one for every slot: an empty one stays.
fn bars(rows: &[Row], days: bool, at: DateTime<Utc>) -> Vec<Bar> {
    let n = if days { DAYS } else { HOURS };
    let mut out: Vec<Bar> = (0..n)
        .rev()
        .map(|back| {
            let t = if days {
                at - Duration::days(back)
            } else {
                at - Duration::hours(back)
            };
            let (key, when, tick) = if days {
                (
                    t.format("%Y-%m-%d").to_string(),
                    t.format("%Y-%m-%d UTC").to_string(),
                    (back % 7 == 0).then(|| t.format("%-d %b").to_string()),
                )
            } else {
                (
                    t.format("%Y-%m-%dT%H").to_string(),
                    t.format("%Y-%m-%d %H:00 UTC").to_string(),
                    (t.hour() % 6 == 0).then(|| t.format("%H:00").to_string()),
                )
            };
            Bar {
                key,
                when,
                tick,
                models: BTreeMap::new(),
                people: BTreeMap::new(),
                per_second: false,
            }
        })
        .collect();
    // A row with no tokens is not drawn, listed or detailed anywhere: its
    // requests are in the span's total and its unknown ones in the note.
    for r in rows.iter().filter(|r| tokens(r) > 0) {
        if let Some(b) = out.iter_mut().find(|b| b.key == r.at) {
            b.models.entry(r.model.clone()).or_default().add(r.into());
            if r.local() {
                let t = b.people.entry(r.person.clone()).or_default();
                *t = t.saturating_add(tokens(r));
            }
        }
    }
    out
}

/// One of the things a span draws: a model with a colour, or `other`.
struct Part {
    slot: Option<usize>,
    /// None for `other`.
    model: Option<String>,
}

/// What the span draws, in stacking order: its biggest models that hold a
/// colour, then `other` if anything is left.
fn parts(rows: &[Row], bars: &[Bar], book: &Book) -> Vec<Part> {
    let own: Vec<Part> = biggest_rows(rows)
        .into_iter()
        .filter_map(|m| {
            slot_of(book, m).map(|i| Part {
                slot: Some(i),
                model: Some(m.to_owned()),
            })
        })
        .collect();
    let held = |m: &str| own.iter().any(|p| p.model.as_deref() == Some(m));
    let rest = bars
        .iter()
        .flat_map(|b| b.models.iter())
        .any(|(m, s)| !held(m) && s.tokens() > 0);
    let mut parts = own;
    if rest {
        parts.push(Part {
            slot: None,
            model: None,
        });
    }
    parts
}

/// A clean top for the axis, at or above `max`.
fn nice(max: u64) -> u64 {
    if max == 0 {
        return 0;
    }
    let mut unit = 1u64;
    while max / unit >= 10 {
        unit *= 10;
    }
    [2, 5, 10]
        .into_iter()
        .map(|m| unit.saturating_mul(m))
        .find(|&v| v >= max)
        .unwrap_or(max)
}

const PLOT_TOP: f64 = 8.0;
const AXIS_WIDTH: u32 = 46;
/// Below the base, room for the tick labels.
const UNDER: u32 = 26;

/// How a chart is drawn: where its base is, and how much of its slot a bar
/// fills (the rest is air).
#[derive(Clone, Copy)]
struct Frame {
    base: f64,
    share: f64,
}

/// The spans' charts.
const SPAN: Frame = Frame {
    base: 170.0,
    share: 0.6,
};
const CORNER: f64 = 3.0;
const GAP: f64 = 2.0;

fn height_of(v: u64, top: u64, base: f64) -> f64 {
    if top == 0 {
        return base;
    }
    base - (base - PLOT_TOP) * (v as f64 / top as f64)
}

fn rect(out: &mut String, class: &str, x: f64, w: f64, y: f64, h: f64, rx: Option<f64>) {
    let round = rx.map_or_else(String::new, |r| format!(" rx=\"{r}\""));
    let _ = write!(
        out,
        "<rect class=\"{class}\" x=\"{x:.3}%\" width=\"{w:.3}%\" y=\"{y:.1}\" height=\"{h:.1}\"{round}/>"
    );
}

/// One bar's stack, on a percentage x so it holds at any width while its
/// labels keep their size. Its top is round and its foot square.
fn stack(out: &mut String, bar: &Bar, parts: &[Part], top: u64, x: f64, w: f64, base: f64) {
    let mut drawn = Vec::new();
    let mut below = 0u64;
    let held = |m: &str| parts.iter().any(|p| p.model.as_deref() == Some(m));
    for p in parts {
        let size = match &p.model {
            Some(m) => bar.models.get(m).map_or(0, |s| s.tokens()),
            None => total(
                bar.models
                    .iter()
                    .filter(|(m, _)| !held(m))
                    .map(|(_, s)| s.tokens()),
            ),
        };
        if size == 0 {
            continue;
        }
        let up = below.saturating_add(size);
        drawn.push((
            class(p.slot),
            height_of(up, top, base),
            height_of(below, top, base),
            below > 0,
        ));
        below = up;
    }
    let last = drawn.len().saturating_sub(1);
    for (i, (class, y, foot, gap)) in drawn.iter().enumerate() {
        let foot = if *gap { foot - GAP } else { *foot };
        let h = (foot - y).max(1.0);
        if i == last && h > CORNER {
            rect(out, class, x, w, *y, h, Some(CORNER));
            rect(out, class, x, w, y + CORNER, h - CORNER, None);
        } else {
            rect(out, class, x, w, *y, h, None);
        }
    }
}

/// About how many output tokens a second `model`'s `requests` in flight
/// make: the count times the model's mean speed a request, from the last
/// five minutes or else the last 24 hours. None when the model has no speed,
/// or it rounds to nothing.
fn flight_rate(u: &Usage, model: &str, requests: u64) -> Option<u64> {
    let mean = |rows: &[Row]| {
        let mut s = Sum::default();
        for r in rows.iter().filter(|r| r.model == model) {
            s.add(r.into());
        }
        s.rate()
    };
    let v = mean(&u.last_5m).or_else(|| mean(&u.hours))? * requests as f64;
    (v >= 0.5).then(|| v.round() as u64)
}

fn chart(bars: &[Bar], parts: &[Part], name: &str, frame: Frame) -> String {
    let max = bars.iter().map(Bar::tokens).max().unwrap_or(0);
    let top = nice(max);
    let base = frame.base;
    let height = base as u32 + UNDER;
    let mut axis = format!(
        "<svg class=\"usage-axis\" width=\"{AXIS_WIDTH}\" height=\"{height}\" aria-hidden=\"true\">"
    );
    let mut grid = String::new();
    let ticks: &[u64] = if top == 0 { &[0] } else { &[0, top / 2, top] };
    for &t in ticks {
        let y = height_of(t, top, base);
        let _ = write!(
            axis,
            "<text x=\"{}\" y=\"{:.1}\">{}</text>",
            AXIS_WIDTH - 8,
            y + 4.0,
            compact(t)
        );
        let _ = write!(
            grid,
            "<line class=\"{}\" x1=\"0\" x2=\"100%\" y1=\"{y:.1}\" y2=\"{y:.1}\"/>",
            if t == 0 { "base" } else { "grid" }
        );
    }
    axis.push_str("</svg>");

    let slot = 100.0 / bars.len() as f64;
    let w = slot * frame.share;
    let mut marks = String::new();
    let mut labels = String::new();
    for (i, bar) in bars.iter().enumerate() {
        let x = i as f64 * slot;
        if let Some(tick) = &bar.tick {
            let _ = write!(
                labels,
                "<text class=\"tick\" x=\"{:.3}%\" y=\"{}\">{}</text>",
                x + slot / 2.0,
                height - 6,
                escape(tick)
            );
        }
        if bar.models.is_empty() {
            continue;
        }
        let _ = write!(
            marks,
            "<g class=\"bar\" data-bar=\"{}\" role=\"img\"><title>{}</title>",
            escape(&bar.key),
            bar.detail()
        );
        rect(&mut marks, "hit", x, slot, 0.0, base, None);
        stack(&mut marks, bar, parts, top, x + (slot - w) / 2.0, w, base);
        marks.push_str("</g>");
    }
    format!(
        "<div class=\"usage-plot\">{axis}<svg class=\"usage-bars\" width=\"100%\" \
         height=\"{height}\" role=\"group\" aria-label=\"{}\">{grid}{labels}{marks}</svg></div>",
        escape(name)
    )
}

fn legend(parts: &[Part]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let mut out = String::from("<ul class=\"usage-legend\">");
    for p in parts {
        let name = p.model.as_deref().map_or("other".to_owned(), called);
        let _ = write!(out, "<li>{}{name}</li>", swatch(p.slot));
    }
    out.push_str("</ul>");
    out
}

/// Every bar with something in it as rows, newest first: the detail with no
/// script, and for anyone who wants numbers rather than heights.
fn table(bars: &[Bar], days: bool) -> String {
    let filled: Vec<&Bar> = bars.iter().rev().filter(|b| !b.models.is_empty()).collect();
    if filled.is_empty() {
        return String::new();
    }
    let unknown = filled
        .iter()
        .any(|b| b.models.values().any(|s| s.unknown > 0));
    let head = if days { "Day" } else { "Hour" };
    let mut rows = String::new();
    for b in filled {
        for (name, s) in &b.models {
            let _ = write!(
                rows,
                "<tr><td data-label=\"{head}\">{}</td><td data-label=\"Model\">{}</td>\
                 <td class=\"n\" data-label=\"Input\">{}</td>\
                 <td class=\"n\" data-label=\"Output\">{}</td>\
                 <td class=\"n\" data-label=\"Cached\">{}</td>\
                 <td class=\"n\" data-label=\"Hits\">{}</td>\
                 <td class=\"n\" data-label=\"Tokens/s\">{}</td>\
                 <td class=\"n\" data-label=\"Requests\">{}</td>",
                escape(&b.when),
                called(name),
                full(s.input),
                full(s.output),
                full(s.cached),
                s.hits().unwrap_or_else(|| "-".to_owned()),
                s.speed().unwrap_or_else(|| "-".to_owned()),
                full(s.requests),
            );
            if unknown {
                let _ = write!(
                    rows,
                    "<td class=\"n\" data-label=\"Unknown\">{}</td>",
                    full(s.unknown)
                );
            }
            rows.push_str("</tr>\n");
        }
    }
    format!(
        "<details class=\"usage-table\"><summary>Every bar by model</summary>\
         <div class=\"table-wrap\"><table><thead><tr><th>{head}</th><th>Model</th>\
         <th class=\"n\">Input</th><th class=\"n\">Output</th><th class=\"n\">Cached</th>\
         <th class=\"n\">Hits</th><th class=\"n\">Tokens/s</th>\
         <th class=\"n\">Requests</th>{}</tr></thead><tbody>\n{rows}</tbody></table></div></details>",
        if unknown {
            "<th class=\"n\">Unknown</th>"
        } else {
            ""
        }
    )
}

fn span(rows: &[Row], days: bool, u: &Usage, book: &Book) -> String {
    let (key, words, name) = if days {
        ("days", "these 30 days", "Tokens per day, by model")
    } else {
        ("hours", "these 24 hours", "Tokens per hour, by model")
    };
    let bars = bars(rows, days, u.at);
    let parts = parts(rows, &bars, book);
    let mut sum = Sum::default();
    let any = !rows.is_empty();
    for r in rows {
        sum.add(r.into());
    }
    let mut total = if any {
        format!(
            "<b>{}</b> tokens, {}, in {words}.",
            full(sum.tokens()),
            plural(sum.requests, "request")
        )
    } else if u.behind_bytes > 0 {
        // The gate reads oldest first, so the unread records can be these.
        format!("Nothing read yet for {words}.")
    } else {
        format!("No requests through the gateway in {words}.")
    };
    if let Some(hits) = sum.hits() {
        let _ = write!(total, " <b>{hits}</b> of input came from the cache.");
    }
    if let Some(speed) = sum.speed() {
        let _ = write!(
            total,
            " A streamed answer ran at <b>{speed}</b> tokens/s on average."
        );
    }
    if sum.unknown > 0 {
        let _ = write!(
            total,
            " <span class=\"usage-unknown\">{} with unknown usage.</span>",
            plural(sum.unknown, "request")
        );
    }
    // Said apart, so a person's local work never reads as a factory's.
    let local = total_of_local(&bars);
    if local > 0 {
        let _ = write!(
            total,
            " Of these, <b>{}</b> tokens were local work through the gateway.",
            full(local)
        );
    }
    format!(
        "<div class=\"usage-span\" data-span=\"{key}\"><p class=\"usage-total\">{total}</p>\
         {}{}<p class=\"usage-detail\" aria-live=\"polite\" hidden></p>{}{}</div>\n",
        legend(&parts),
        chart(&bars, &parts, name, SPAN),
        by_model(&bars, book),
        table(&bars, days),
    )
}

/// Each model's span added up, with what a request of it was like: the
/// typical size, how much came from the cache and how fast it streamed.
fn by_model(bars: &[Bar], book: &Book) -> String {
    let mut all: BTreeMap<&str, Sum> = BTreeMap::new();
    for (name, s) in bars.iter().flat_map(|b| b.models.iter()) {
        all.entry(name).or_default().add(*s);
    }
    if all.is_empty() {
        return String::new();
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(name, s)| (Reverse(s.tokens()), *name));
    let mut rows = String::new();
    for (name, s) in all {
        let _ = writeln!(
            rows,
            "<tr><td data-label=\"Model\">{}{}</td>\
             <td class=\"n\" data-label=\"Requests\">{}</td>\
             <td class=\"n\" data-label=\"Input\">{}</td>\
             <td class=\"n\" data-label=\"Output\">{}</td>\
             <td class=\"n\" data-label=\"Hits\">{}</td>\
             <td class=\"n\" data-label=\"Tokens/s\">{}</td></tr>",
            swatch(slot_of(book, name)),
            called(name),
            full(s.requests),
            s.per_request(s.input),
            s.per_request(s.output),
            s.hits().unwrap_or_else(|| "-".to_owned()),
            s.speed().unwrap_or_else(|| "-".to_owned()),
        );
    }
    format!(
        "<div class=\"usage-models table-wrap\"><table><thead><tr><th>Model</th>\
         <th class=\"n\">Requests</th><th class=\"n\">Input a request</th>\
         <th class=\"n\">Output a request</th><th class=\"n\">Cache hits</th>\
         <th class=\"n\">Tokens/s a request</th></tr></thead><tbody>\n{rows}</tbody></table></div>"
    )
}

fn total_of_local(bars: &[Bar]) -> u64 {
    total(bars.iter().flat_map(|b| b.people.values().copied()))
}

/// A list of models and numbers beside a figure: the first six named, the
/// rest as `other`.
fn split(rows: &[(String, u64)], book: &Book) -> String {
    split_with(rows, book, |_| None)
}

/// `split`, with `extra` of each model beside its number when it has one,
/// added up for `other`. When any row has one, every row gets the column,
/// empty where there is none, so the numbers line up.
fn split_with(rows: &[(String, u64)], book: &Book, extra: impl Fn(&str) -> Option<u64>) -> String {
    let any = rows.iter().any(|(m, n)| *n > 0 && extra(m).is_some());
    let beside = |v: Option<u64>| match v {
        Some(v) => format!("<span class=\"rate\">≈ {} tok/s</span>", full(v)),
        None if any => "<span class=\"rate\"></span>".to_owned(),
        None => String::new(),
    };
    let mut out = String::from("<ul class=\"usage-split\">");
    let mut rest = 0u64;
    let mut rest_extra: Option<u64> = None;
    for (i, (model, n)) in rows.iter().filter(|(_, n)| *n > 0).enumerate() {
        if i < SLOTS {
            let _ = write!(
                out,
                "<li>{}<span>{}</span><span class=\"n\">{}</span>{}</li>",
                swatch(slot_of(book, model)),
                called(model),
                full(*n),
                beside(extra(model))
            );
        } else {
            rest = rest.saturating_add(*n);
            if let Some(v) = extra(model) {
                rest_extra = Some(rest_extra.unwrap_or(0).saturating_add(v));
            }
        }
    }
    if rest > 0 {
        let _ = write!(
            out,
            "<li>{}<span>other</span><span class=\"n\">{}</span>{}</li>",
            swatch(None),
            full(rest),
            beside(rest_extra)
        );
    }
    out.push_str("</ul>");
    out
}

/// `(model, n)` added up and biggest first, ties by name.
fn added(pairs: impl Iterator<Item = (String, u64)>) -> Vec<(String, u64)> {
    let mut all: BTreeMap<String, u64> = BTreeMap::new();
    for (model, n) in pairs {
        let e = all.entry(model).or_default();
        *e = e.saturating_add(n);
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(model, n)| (Reverse(*n), model.clone()));
    all
}

/// The line of the last seconds: an area under a line on a fixed box that
/// stretches to the width, with the peak and the ends named. The page's
/// policy refuses inline styles, so this is attributes and classes only.
fn line_chart(line: &[u64]) -> String {
    const W: usize = LIVE_SECONDS - 1;
    const H: f64 = 80.0;
    let peak = line.iter().copied().max().unwrap_or(0);
    let y = |n: u64| {
        if peak == 0 {
            H
        } else {
            H - (H - 2.0) * (n as f64 / peak as f64)
        }
    };
    let mut points = String::new();
    for (x, n) in line.iter().enumerate() {
        let _ = write!(points, "{}{x},{:.1}", if x == 0 { "" } else { " " }, y(*n));
    }
    let last = line.last().copied().unwrap_or(0);
    format!(
        "<figure class=\"usage-line\">\
         <svg viewBox=\"0 0 {W} {H}\" preserveAspectRatio=\"none\" role=\"img\" \
         aria-label=\"Output tokens per second, a point a second for 5 minutes: peak {peak}, last {last}\">\
         <polygon class=\"usage-line-area\" points=\"0,{H} {points} {W},{H}\"/>\
         <polyline class=\"usage-line-stroke\" points=\"{points}\" \
         vector-effect=\"non-scaling-stroke\"/></svg>\
         <figcaption><span>5 min ago</span><span>peak {}</span><span>now</span></figcaption>\
         </figure>",
        full(peak)
    )
}

/// `(model, requests)` in flight, biggest first: the live line's when it
/// says, else the 30-second answer's. None when neither knows.
fn flights(u: &Usage, live: Option<&Live>) -> Option<Vec<(String, u64)>> {
    if let Some(f) = live.and_then(|l| l.in_flight.as_ref()) {
        return Some(added(f.iter().map(|f| (f.model.clone(), f.requests))));
    }
    u.in_flight
        .as_ref()
        .map(|f| added(f.iter().map(|f| (f.model.clone(), f.requests))))
}

/// Requests in flight: the count, and by model the count and its rate.
fn flight_block(u: &Usage, book: &Book, live: Option<&Live>) -> String {
    let head = "<h3>Requests in flight</h3>";
    let Some(by_model) = flights(u, live) else {
        return format!("{head}<p class=\"usage-none\">In flight: not known</p>");
    };
    let all = total(by_model.iter().map(|(_, n)| *n));
    let requests: BTreeMap<&str, u64> = by_model.iter().map(|(m, n)| (m.as_str(), *n)).collect();
    format!(
        "{head}<p class=\"usage-figure\">{}</p>{}",
        full(all),
        split_with(&by_model, book, |m| {
            flight_rate(u, m, requests.get(m).copied().unwrap_or(0))
        })
    )
}

/// A figure with its unit in small, and what it is under it.
fn rate_figure(class: &str, n: Option<u64>, what: &str) -> String {
    let n = n.map_or_else(|| "–".to_owned(), full);
    format!(
        "<div class=\"{class}\"><p class=\"usage-rate\"><b>{n}</b><small>t/s</small></p>\
         <p class=\"usage-sub\">{what}</p></div>"
    )
}

/// Output tokens per second: the rate now, the mean of the last 5 minutes,
/// and the line of them, a point a second. The rate now is an estimate,
/// each model's requests in flight times its mean speed a request, since
/// the line's last seconds are short while answers still stream. Without
/// the seconds, the mean comes from the minutes and there is no line.
fn graph_block(u: &Usage, live: Option<&Live>) -> String {
    let head = "<h3>Output tokens per second, last 5 minutes</h3>";
    let now = flights(u, live).and_then(|f| {
        let rates: Vec<u64> = f
            .iter()
            .filter_map(|(m, n)| flight_rate(u, m, *n))
            .collect();
        (!rates.is_empty()).then(|| total(rates.into_iter()))
    });
    let now_said = match flights(u, live) {
        None => "now; in flight not known".to_owned(),
        Some(f) => {
            let n = total(f.iter().map(|(_, n)| *n));
            format!("now, {} in flight", plural(n, "request"))
        }
    };
    let (mean, chart) = match live.and_then(|l| l.seconds.as_ref()) {
        Some(s) => {
            let line = s.line();
            let all = total(line.iter().copied());
            (
                Some((all as f64 / LIVE_SECONDS as f64).round() as u64),
                line_chart(&line),
            )
        }
        None if u.last_5m.is_empty() && u.behind_bytes > 0 => (
            None,
            "<p class=\"usage-noline\">Nothing read yet</p>".to_owned(),
        ),
        None => {
            // `last_5m` is five whole minutes and the one in progress.
            let seconds = 300.0 + f64::from(u.at.second());
            let out = total(u.last_5m.iter().map(|r| r.output));
            (
                Some((out as f64 / seconds).round() as u64),
                "<p class=\"usage-noline\">No line: no seconds have come from the \
                 gateway.</p>"
                    .to_owned(),
            )
        }
    };
    format!(
        "{head}<div class=\"usage-pair\"><div class=\"usage-figures\">{}{}</div>{chart}</div>",
        rate_figure("usage-now-rate", now, &now_said),
        rate_figure("usage-avg", mean, "5-minute average"),
    )
}

/// The two blocks the page's live stream sends each second: requests in
/// flight, and the graph of output tokens per second.
pub fn live_parts(v: &Panel<'_>) -> Option<(String, String)> {
    match v {
        Panel::Read {
            usage, book, live, ..
        } => Some((flight_block(usage, book, *live), graph_block(usage, *live))),
        _ => None,
    }
}

/// Tokens, input and output, in the last 60 whole minutes, by model, with the
/// share of input from the cache, the mean speed of a request and the
/// requests whose usage is not known. The minute in progress is left out,
/// so the total moves once a minute.
fn hour_block(u: &Usage, book: &Book) -> String {
    let Some(rows) = &u.last_60m else {
        return "<p class=\"usage-none\">Needs a newer gate</p>".to_owned();
    };
    if rows.is_empty() && u.behind_bytes > 0 {
        return "<p class=\"usage-none\">Nothing read yet</p>".to_owned();
    }
    let by_model = added(rows.iter().map(|r| (r.model.clone(), tokens(r))));
    let all = total(by_model.iter().map(|(_, n)| *n));
    let mut sum = Sum::default();
    for r in rows {
        sum.add(r.into());
    }
    let mut said = Vec::new();
    if let Some(hits) = sum.hits() {
        said.push(format!("{hits} of input from the cache"));
    }
    if let Some(speed) = sum.speed() {
        said.push(format!("{speed} tokens/s a request"));
    }
    let cache = if said.is_empty() {
        String::new()
    } else {
        format!("<p class=\"usage-unknown\">{}</p>", said.join(", "))
    };
    let unknown = total(rows.iter().map(|r| r.unknown));
    let unknown = if unknown > 0 {
        format!(
            "<p class=\"usage-unknown\">{} with unknown usage</p>",
            plural(unknown, "request")
        )
    } else {
        String::new()
    };
    format!(
        "<p class=\"usage-figure\">{}</p>{}{cache}{unknown}",
        full(all),
        split(&by_model, book)
    )
}

fn now_block(u: &Usage, book: &Book, live: Option<&Live>) -> String {
    format!(
        "<div class=\"usage-nows\">\
         <div class=\"usage-now\" id=\"usage-flight\">{}</div>\
         <div class=\"usage-now usage-graph-now\" id=\"usage-second\">{}</div>\
         <div class=\"usage-hour\"><h3>Tokens, last 60 minutes</h3>{}</div></div>\n",
        flight_block(u, book, live),
        graph_block(u, live),
        hour_block(u, book)
    )
}

fn notes(u: &Usage, age: i64, failed: bool) -> String {
    let mut out = String::new();
    if age > OLD_SECONDS {
        let lead = if failed {
            "Token use is not available. "
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "<p class=\"usage-note\">{lead}The last numbers, read {}.</p>",
            ago(age)
        );
    }
    if u.behind_bytes > 0 {
        let _ = writeln!(
            out,
            "<p class=\"usage-note\">Still catching up: these totals are incomplete. {} left to read.</p>",
            plural(u.behind_bytes, "byte")
        );
    }
    if u.unreadable > 0 || u.first_error.is_some() {
        let count = if u.unreadable > 0 {
            format!(
                "{} did not read and {} not counted. ",
                plural(u.unreadable, "line"),
                if u.unreadable == 1 { "is" } else { "are" }
            )
        } else {
            String::new()
        };
        let first = u
            .first_error
            .as_deref()
            .map_or_else(String::new, |e| format!("<code>{}</code>", escape(e)));
        let _ = writeln!(out, "<p class=\"usage-note\">{count}{first}</p>");
    }
    out
}

/// What goes inside the panel's section; `/usage.json` carries this.
pub fn body(v: &Panel<'_>) -> String {
    let head = |side: &str| {
        format!("<div class=\"panel-head\"><h2>Token use</h2><span>{side}</span></div>\n")
    };
    match v {
        Panel::Unread => format!(
            "{}<p class=\"lede pad\">Token use has not been read yet. \
             It is read every 30 seconds.</p>\n",
            head("")
        ),
        Panel::Unavailable => format!(
            "{}<p class=\"lede pad\">Token use is not available. The gate gave no usable \
             answer. If it is older than this chat, <code>sudo industry upgrade</code> \
             brings the verb.</p>\n",
            head("")
        ),
        Panel::Read {
            usage: u,
            book,
            age,
            failed,
            live,
        } => format!(
            "{}{}{}<div class=\"usage-graph\">\n\
             <fieldset class=\"usage-switch\"><legend>Span shown</legend>\
             <label><input type=\"radio\" name=\"usage-span\" value=\"hours\" checked>24 hours</label>\
             <label><input type=\"radio\" name=\"usage-span\" value=\"days\">30 days</label></fieldset>\n\
             {}{}</div>\n",
            head(&format!(
                "Through the gateway. Times are UTC. Read {}.",
                ago(*age)
            )),
            notes(u, *age, *failed),
            now_block(u, book, *live),
            span(&u.hours, false, u, book),
            span(&u.days, true, u, book),
        ),
    }
}

/// The panel as the first page holds it.
pub fn section(v: &Panel<'_>) -> String {
    format!(
        "<section class=\"panel usage\" id=\"usage\">\
         <p class=\"usage-note\" id=\"usage-offline\" hidden>This page cannot reach the server. \
         These numbers are not updating.</p><div id=\"usage-body\">{}</div></section>\n",
        body(v)
    )
}

/// How many UTC days the dashboard's Performance section covers, and so the
/// bridge's `tokens` (tehas-app/tehas#1797).
pub const BRIDGE_DAYS: i64 = 10;
/// The most models `tokens` may name.
pub const BRIDGE_MODELS: usize = 20;
/// The longest model name `tokens` may carry, in characters.
pub const BRIDGE_MODEL_CHARS: usize = 80;
/// The largest count the dashboard takes. A bigger one is held at it, so a
/// day or model is not dropped whole for one count no gateway reaches.
pub const BRIDGE_MAX: u64 = 1_000_000_000_000_000;

/// The bridge's `tokens` for one factory: `u`, already narrowed to that
/// factory, over the [`BRIDGE_DAYS`] UTC days that end on `today`. A day or
/// model with no tokens is left out; requests whose usage could not be read
/// are counted in `unknown` and never as zero tokens. Models are the biggest
/// first, and a name the dashboard would refuse is left out rather than
/// changed, so no two models are merged under one name.
pub fn bridge_tokens(u: &Usage, today: NaiveDate) -> Value {
    let first = today - Duration::days(BRIDGE_DAYS - 1);
    let rows: Vec<&Row> = u
        .days
        .iter()
        .filter(|r| {
            NaiveDate::parse_from_str(&r.at, "%Y-%m-%d").is_ok_and(|d| d >= first && d <= today)
        })
        .collect();
    let mut days: BTreeMap<&str, Sum> = BTreeMap::new();
    let mut models: BTreeMap<&str, Sum> = BTreeMap::new();
    for r in &rows {
        days.entry(r.at.as_str()).or_default().add((*r).into());
        models.entry(r.model.as_str()).or_default().add((*r).into());
    }
    let counts = |s: &Sum| {
        json!({
            "requests": s.requests.min(BRIDGE_MAX),
            "input": s.input.min(BRIDGE_MAX),
            "output": s.output.min(BRIDGE_MAX),
            "cached": s.cached.min(BRIDGE_MAX),
        })
    };
    let days: Vec<Value> = days
        .iter()
        .filter(|(_, s)| s.tokens() > 0)
        .map(|(d, s)| {
            let mut v = counts(s);
            v["date"] = json!(d);
            v
        })
        .collect();
    let mut ranked: Vec<(&str, Sum)> = models
        .into_iter()
        .filter(|(m, s)| s.tokens() > 0 && bridge_model(m))
        .collect();
    ranked.sort_by_key(|(m, s)| (Reverse(s.tokens()), *m));
    let models: Vec<Value> = ranked
        .iter()
        .take(BRIDGE_MODELS)
        .map(|(m, s)| {
            let mut v = counts(s);
            v["model"] = json!(m);
            v
        })
        .collect();
    let unknown = total(rows.iter().map(|r| r.unknown)).min(BRIDGE_MAX);
    json!({"days": days, "models": models, "unknown": unknown})
}

/// A model name as the dashboard shows it: one line of 1 to 80 characters.
fn bridge_model(m: &str) -> bool {
    (1..=BRIDGE_MODEL_CHARS).contains(&m.chars().count()) && !m.chars().any(char::is_control)
}
