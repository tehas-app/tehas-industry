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
use serde_json::Value;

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
pub fn narrow(v: &Value, factory: &str) -> Value {
    let mut out = v.clone();
    for key in ["in_flight", "last_5m", "minutes", "hours", "days"] {
        if let Some(rows) = out.get_mut(key).and_then(Value::as_array_mut) {
            rows.retain(|r| r["factory"] == factory);
        }
    }
    if let Some(o) = out.as_object_mut() {
        o.remove("first_error");
    }
    out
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
    },
}

/// `1,234,567`.
fn full(n: u64) -> String {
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

fn plural(n: u64, one: &str) -> String {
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
/// The last minutes: few bars, and the page's live figure, so taller and
/// fuller.
const LIVE: Frame = Frame {
    base: 250.0,
    share: 0.78,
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

/// The last five whole minutes and the one in progress, each its tokens over
/// its seconds: 60, or as many as the minute in progress has run. Rows are
/// counted when an answer ended, so a long answer lands in one minute: this
/// is a meter, not a measure.
fn minute_bars(rows: &[Row], at: DateTime<Utc>) -> Vec<Bar> {
    let mut out: Vec<Bar> = (0..=5)
        .rev()
        .map(|back| {
            let t = at - Duration::minutes(back);
            Bar {
                key: t.format("%Y-%m-%dT%H:%M").to_string(),
                when: t.format("%H:%M UTC").to_string(),
                tick: Some(t.format("%H:%M").to_string()),
                models: BTreeMap::new(),
                people: BTreeMap::new(),
                per_second: true,
            }
        })
        .collect();
    let elapsed = u64::from(at.second()).max(1);
    let last = out.len() - 1;
    for (i, b) in out.iter_mut().enumerate() {
        let seconds = if i == last { elapsed } else { 60 };
        let per = |n: u64| (n as f64 / seconds as f64).round() as u64;
        for r in rows.iter().filter(|r| r.at == b.key) {
            let s = b.models.entry(r.model.clone()).or_default();
            s.input = s.input.saturating_add(per(r.input));
            s.output = s.output.saturating_add(per(r.output));
        }
        b.models.retain(|_, s| s.tokens() > 0);
    }
    out
}

/// Tokens per second in the last minutes, by model, when the gate gives the
/// minutes and any of them has tokens.
fn pace(u: &Usage, book: &Book) -> String {
    let bars = minute_bars(&u.minutes, u.at);
    if bars.iter().all(|b| b.models.is_empty()) {
        return String::new();
    }
    let parts = parts(&u.minutes, &bars, book);
    format!(
        "<div class=\"usage-span usage-pace\" data-span=\"minutes\">\
         <h3>Tokens per second, last 5 minutes</h3>{}{}\
         <p class=\"usage-detail\" aria-live=\"polite\" hidden></p></div>\n",
        legend(&parts),
        chart(&bars, &parts, "Tokens per second, by minute", LIVE),
    )
}

/// About how many tokens a second the requests in flight make: each model's
/// requests times its mean speed a request, from the last five minutes or
/// else the last 24 hours. None when no model in flight has a speed.
fn flight_rate(u: &Usage, flights: &[Flight]) -> Option<u64> {
    let mean = |rows: &[Row], model: &str| {
        let mut s = Sum::default();
        for r in rows.iter().filter(|r| r.model == model) {
            s.add(r.into());
        }
        s.rate()
    };
    let mut any = false;
    let mut sum = 0.0;
    for f in flights {
        if let Some(v) = mean(&u.last_5m, &f.model).or_else(|| mean(&u.hours, &f.model)) {
            any = true;
            sum += v * f.requests as f64;
        }
    }
    (any && sum >= 0.5).then(|| sum.round() as u64)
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
    let mut out = String::from("<ul class=\"usage-split\">");
    let mut rest = 0u64;
    for (i, (model, n)) in rows.iter().filter(|(_, n)| *n > 0).enumerate() {
        if i < SLOTS {
            let _ = write!(
                out,
                "<li>{}<span>{}</span><span class=\"n\">{}</span></li>",
                swatch(slot_of(book, model)),
                called(model),
                full(*n)
            );
        } else {
            rest = rest.saturating_add(*n);
        }
    }
    if rest > 0 {
        let _ = write!(
            out,
            "<li>{}<span>other</span><span class=\"n\">{}</span></li>",
            swatch(None),
            full(rest)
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

fn now_block(u: &Usage, book: &Book) -> String {
    let flying = match &u.in_flight {
        None => "<div class=\"usage-now\"><h3>Requests in flight</h3>\
                 <p class=\"usage-none\">In flight: not known</p></div>"
            .to_owned(),
        Some(flights) => {
            let by_model = added(flights.iter().map(|f| (f.model.clone(), f.requests)));
            let all = total(by_model.iter().map(|(_, n)| *n));
            let meter = flight_rate(u, flights).map_or_else(String::new, |v| {
                format!(
                    "<p class=\"usage-meter\"><i class=\"usage-live\" aria-hidden=\"true\"></i>\
                     <b>≈ {}</b><span>tokens/s now</span></p>",
                    full(v)
                )
            });
            format!(
                "<div class=\"usage-now\"><h3>Requests in flight</h3>\
                 <p class=\"usage-figure\">{}</p>{}{meter}</div>",
                full(all),
                split(&by_model, book)
            )
        }
    };
    // `last_5m` is five whole minutes and the one in progress.
    let minutes = 5.0 + f64::from(u.at.second()) / 60.0;
    let per_minute = |tokens: u64| (tokens as f64 / minutes).round() as u64;
    let by_model = added(u.last_5m.iter().map(|r| (r.model.clone(), tokens(r))));
    let all = total(by_model.iter().map(|(_, n)| *n));
    let rates: Vec<(String, u64)> = by_model
        .into_iter()
        .map(|(m, n)| (m, per_minute(n)))
        .collect();
    let mut five = Sum::default();
    for r in &u.last_5m {
        five.add(r.into());
    }
    let mut said = Vec::new();
    if let Some(hits) = five.hits() {
        said.push(format!("{hits} of input from the cache"));
    }
    if let Some(speed) = five.speed() {
        said.push(format!("{speed} tokens/s a request"));
    }
    let cache = if said.is_empty() {
        String::new()
    } else {
        format!("<p class=\"usage-unknown\">{}</p>", said.join(", "))
    };
    let unknown = total(u.last_5m.iter().map(|r| r.unknown));
    let unknown = if unknown > 0 {
        format!(
            "<p class=\"usage-unknown\">{} with unknown usage</p>",
            plural(unknown, "request")
        )
    } else {
        String::new()
    };
    let rate = if u.last_5m.is_empty() && u.behind_bytes > 0 {
        "<p class=\"usage-none\">Nothing read yet</p>".to_owned()
    } else {
        format!(
            "<p class=\"usage-figure\">{}</p>{}{cache}{unknown}",
            full(per_minute(all)),
            split(&rates, book)
        )
    };
    format!(
        "<div class=\"usage-nows\">{flying}<div class=\"usage-now\"><h3>Tokens per minute, last 5 \
         minutes</h3>{rate}</div></div>\n"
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
            now_block(u, book) + &pace(u, book),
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
