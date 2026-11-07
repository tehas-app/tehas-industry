//! The line's record of each factory of `[workshop]` (`queue::line`): the workshop
//! writes one each millwright pass, and the loop reads the latest into the
//! status snapshot each turn, so `industry status` and the landing page show
//! it. `industry status --line` prints them as one table.

use queue::line::{Column, Record};
use serde::{Deserialize, Serialize};
use settings::Settings;

use crate::liveness::Probe;
use crate::workshop::STATE;

/// One factory's latest record as the loop read it, or why it has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub factory: String,
    pub record: Option<Record>,
    pub problem: Option<String>,
}

/// Where the workshop keeps the latest record of `factory`, in its container.
pub fn record_path(factory: &str) -> String {
    format!("{STATE}/line/{factory}.json")
}

/// The record in `text`, as the workshop wrote it for `factory`. One that names
/// another factory is refused: it would show one line under another's name.
pub fn read(factory: &str, text: &str) -> Result<Record, String> {
    let r: Record =
        serde_json::from_str(text).map_err(|e| format!("its line record does not read: {e}"))?;
    if r.factory != factory {
        return Err(format!(
            "its line record is of {:?}, not {factory:?}",
            r.factory
        ));
    }
    Ok(r)
}

/// Each factory of `[workshop]` with its latest record. Empty without
/// `[workshop]`.
pub async fn gather<P: Probe>(probe: &P, settings: &Settings) -> Vec<Line> {
    let Some(workshop) = settings.workshop.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in &workshop.factories {
        let cat = ["cat".to_owned(), record_path(name)];
        let read = match probe.exec(&cat).await {
            Ok(o) if o.ok() => read(name, &String::from_utf8_lossy(&o.stdout)),
            // Before its first pass there is no file, which is no fault.
            Ok(o) => Err(format!("no line record read: {}", o.failure())),
            Err(e) => Err(format!("no line record read: {e}")),
        };
        out.push(match read {
            Ok(r) => Line {
                factory: name.clone(),
                record: Some(r),
                problem: None,
            },
            Err(why) => Line {
                factory: name.clone(),
                record: None,
                problem: Some(why),
            },
        });
    }
    out
}

/// The lines as the table's columns.
pub fn columns(lines: &[Line]) -> Vec<Column> {
    lines
        .iter()
        .map(|l| {
            let r = match (&l.record, &l.problem) {
                (Some(r), None) => Ok(r.clone()),
                (_, Some(why)) => Err(why.clone()),
                (None, None) => Err("none".to_owned()),
            };
            (l.factory.clone(), r)
        })
        .collect()
}

/// One factory's record in a line of `industry status`, at `now`.
pub fn summary(l: &Line, now: i64) -> String {
    let Some(r) = &l.record else {
        return format!("line: {}", l.problem.as_deref().unwrap_or("no record"));
    };
    let age = queue::line::span(now - r.at);
    let stale = if queue::line::stale(r, now) {
        ", stale"
    } else {
        ""
    };
    let feed = if r.feed.on { "on" } else { "off" };
    let Some(q) = &r.queue else {
        return format!("line: queue not read, feed {feed}; recorded {age} ago{stale}");
    };
    let c = &q.counts;
    let oldest = q.oldest_approval.map_or(String::new(), |a| {
        format!(" (oldest {})", queue::line::span(a))
    });
    let allowed = q
        .slots
        .allowed
        .map_or("not decided".to_owned(), |a| a.to_string());
    format!(
        "line: {} can start, {} need approval{oldest}, {} wait, {} stuck, {} running; \
         {} busy of {allowed} allowed; feed {feed}; recorded {age} ago{stale}",
        c.can_start, c.needs_approval, c.waits, c.stuck, c.running, q.slots.busy
    )
}
