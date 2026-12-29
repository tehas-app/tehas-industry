//! The line's record: what one factory was allowed, what stood in its queue
//! and how its millwright's shift went, as of one millwright pass. The workshop
//! writes one each pass; `industry status` and the landing page show the
//! latest of each factory, and [`table`] lays them out as one table.
//!
//! Pure (AGENTS.md rule 4): the caller reads the queue, the status and the
//! shift, and keeps what [`record`] gives.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{State, View};

/// How many issues stand in each state the line is read by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub can_start: u32,
    /// Waits for a person's `tehas:ready`.
    pub needs_approval: u32,
    /// Waits for other issues, or held on a blocker nobody can name.
    pub waits: u32,
    /// In review with a stopped cycle.
    pub stuck: u32,
    /// A run, a planning turn or a plugin's phase is going on.
    pub running: u32,
    /// Held for someone: the millwright's reservation or industry's hold.
    #[serde(default)]
    pub held: u32,
    /// In review, with no stopped cycle.
    #[serde(default)]
    pub in_review: u32,
}

/// The slots of the factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slots {
    /// Its size's concurrency.
    pub lanes: u32,
    /// What industry allows it now; none before industry's first decision
    /// reached the workshop.
    pub allowed: Option<u32>,
    /// The cycles its own status says are running, or the last count known where
    /// that one is higher and the status does not say all that run.
    pub busy: u32,
    /// More or fewer may run than `busy`: the status was stale. After a start of
    /// the workshop no last count is known, and `busy` can be 0 then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy_unsure: bool,
}

impl Slots {
    /// `busy` as a person reads it.
    pub fn busy_said(&self) -> String {
        let unsure = if self.busy_unsure { " (not sure)" } else { "" };
        format!("{}{unsure}", self.busy)
    }
}

/// What the queue read last said, by the time of the pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// When GitHub was read, in seconds since the epoch.
    pub read_at: i64,
    pub slots: Slots,
    pub counts: Counts,
    /// How old the oldest issue that needs approval is, in seconds.
    pub oldest_approval: Option<i64>,
}

/// The millwright's shift in progress.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shift {
    pub started: i64,
    pub minutes: i64,
    /// The context as its first pass settled.
    pub start_context: Option<u64>,
    /// Its highest context so far.
    pub peak: u64,
    /// What ended the shift before it ("hours" or "context"), when this
    /// process saw one end.
    pub last_end: Option<String>,
}

/// The commands the millwright's merge guard held on one day: commands it
/// could not read as a merge and refused without running. A held read gave
/// the session no answer, so a day with many is a day the pass read little.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holds {
    /// The day, in UTC, as `YYYY-MM-DD`.
    pub day: String,
    pub count: u32,
}

/// One factory's line as of one pass.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub factory: String,
    /// When the pass settled, in seconds since the epoch.
    pub at: i64,
    /// A record older than this, in seconds, is stale: the pass max age the
    /// liveness check holds the factory's passes to.
    pub fresh_for: i64,
    /// None when the queue was not read yet.
    pub queue: Option<Queue>,
    /// None when no shift is up.
    pub shift: Option<Shift>,
    /// The guard's holds on the pass's day; none when they were not counted.
    /// Records from before the count have none, and kept records are read
    /// again, so it stays optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Holds>,
}

/// What a pass knows when it writes its record.
#[derive(Clone, Debug)]
pub struct Pass<'a> {
    pub factory: &'a str,
    pub at: i64,
    pub fresh_for: i64,
    /// The last queue read, when there was one: the view, when it was read,
    /// and the slots.
    pub read: Option<(&'a View, i64, Slots)>,
    /// Each open issue's creation time, in seconds since the epoch.
    pub created: &'a BTreeMap<u64, i64>,
    pub shift: Option<Shift>,
    pub holds: Option<Holds>,
}

/// The record of `pass`.
pub fn record(pass: Pass<'_>) -> Record {
    let queue = pass.read.map(|(view, read_at, slots)| Queue {
        read_at,
        slots,
        counts: counts(view),
        oldest_approval: oldest_approval(view, pass.created, pass.at),
    });
    Record {
        factory: pass.factory.to_owned(),
        at: pass.at,
        fresh_for: pass.fresh_for,
        queue,
        shift: pass.shift,
        holds: pass.holds,
    }
}

fn items(view: &View) -> impl Iterator<Item = (u64, &State)> {
    view.loose
        .values()
        .chain(view.epics.values().flat_map(|e| &e.parts))
        .map(|i| (i.issue, &i.state))
}

/// How many of the view's issues stand in each state. An epic counts by its
/// parts only, as the queue starts only those.
pub fn counts(view: &View) -> Counts {
    let mut c = Counts::default();
    for (_, state) in items(view) {
        let n = match state {
            State::CanStart => &mut c.can_start,
            State::NeedsApproval => &mut c.needs_approval,
            State::Waits(_) | State::Unnamed(_) | State::Unreadable => &mut c.waits,
            State::Stuck(_) => &mut c.stuck,
            State::Running | State::Planning | State::Phase(_) => &mut c.running,
            State::Held => &mut c.held,
            State::InReview => &mut c.in_review,
        };
        *n += 1;
    }
    c
}

/// The age at `now` of the oldest issue that needs approval, by its
/// creation; none when no such issue has a known creation time.
pub fn oldest_approval(view: &View, created: &BTreeMap<u64, i64>, now: i64) -> Option<i64> {
    items(view)
        .filter(|(_, s)| **s == State::NeedsApproval)
        .filter_map(|(n, _)| created.get(&n))
        .min()
        .map(|t| (now - t).max(0))
}

/// Whether `r` is too old at `now` to stand for the line.
pub fn stale(r: &Record, now: i64) -> bool {
    now - r.at > r.fresh_for
}

/// A span of seconds as a person reads it.
pub fn span(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..=119 => format!("{s} s"),
        120..=7199 => format!("{} min", s / 60),
        7200..=172_799 => format!("{} h", s / 3600),
        _ => format!("{} days", s / 86_400),
    }
}

fn tokens(n: u64) -> String {
    if n >= 1000 {
        format!("{}k", n / 1000)
    } else {
        n.to_string()
    }
}

/// One factory's column, or why it has none.
pub type Column = (String, Result<Record, String>);

fn queued(r: &Record, f: impl Fn(&Queue) -> String) -> String {
    r.queue.as_ref().map_or_else(|| "not read".to_owned(), f)
}

/// One row's cell of a record at a time.
type Cell = fn(&Record, i64) -> String;

const CELLS: [(&str, Cell); 13] = [
    ("Recorded", |r, now| {
        let age = format!("{} ago", span(now - r.at));
        if stale(r, now) {
            format!("{age}, stale")
        } else {
            age
        }
    }),
    ("Slots allowed", |r, _| {
        queued(r, |q| {
            q.slots.allowed.map_or_else(
                || "not decided".to_owned(),
                |a| format!("{a} of {}", q.slots.lanes),
            )
        })
    }),
    ("Slots busy", |r, _| queued(r, |q| q.slots.busy_said())),
    ("CanStart", |r, _| {
        queued(r, |q| q.counts.can_start.to_string())
    }),
    ("NeedsApproval", |r, _| {
        queued(r, |q| q.counts.needs_approval.to_string())
    }),
    ("Oldest NeedsApproval", |r, _| {
        queued(r, |q| {
            q.oldest_approval.map_or_else(|| "none".to_owned(), span)
        })
    }),
    ("Waits", |r, _| queued(r, |q| q.counts.waits.to_string())),
    ("Stuck", |r, _| queued(r, |q| q.counts.stuck.to_string())),
    ("Running", |r, _| {
        queued(r, |q| q.counts.running.to_string())
    }),
    ("Queue read", |r, now| {
        queued(r, |q| format!("{} ago", span(now - q.read_at)))
    }),
    ("Shift", |r, _| match &r.shift {
        None => "none up".to_owned(),
        Some(s) => format!(
            "{} min, context {} at start, peak {}",
            s.minutes,
            s.start_context
                .map_or_else(|| "not settled".to_owned(), tokens),
            tokens(s.peak)
        ),
    }),
    ("Last shift ended on", |r, _| {
        r.shift
            .as_ref()
            .and_then(|s| s.last_end.clone())
            .unwrap_or_else(|| "not seen".to_owned())
    }),
    ("Guard holds", |r, _| {
        r.holds.as_ref().map_or_else(
            || "not counted".to_owned(),
            |h| format!("{} on {}", h.count, h.day),
        )
    }),
];

/// The table's rows, each a label and one cell per column, at `now`. The
/// first row says how old each record is, and a stale one says so.
pub fn rows(columns: &[Column], now: i64) -> Vec<(&'static str, Vec<String>)> {
    CELLS
        .iter()
        .map(|(label, cell)| {
            let row = columns
                .iter()
                .map(|(_, r)| match r {
                    Ok(r) => cell(r, now),
                    Err(why) => format!("no record: {why}"),
                })
                .collect();
            (*label, row)
        })
        .collect()
}

/// The records as one Markdown table, a column per factory, at `now`.
pub fn table(columns: &[Column], now: i64) -> String {
    let cell = |s: &str| s.replace('|', "\\|");
    let mut out = String::from("|");
    for (name, _) in columns {
        out.push_str(&format!(" | {}", cell(name)));
    }
    out.push_str(" |\n|---");
    out.push_str(&"|---".repeat(columns.len()));
    out.push_str("|\n");
    for (label, row) in rows(columns, now) {
        out.push_str(&format!("| {label}"));
        for c in row {
            out.push_str(&format!(" | {}", cell(&c)));
        }
        out.push_str(" |\n");
    }
    out
}
