//! One record per request, and the totals made from them. A record holds
//! counts, never a prompt or an answer.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

use crate::usage::Usage;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When the answer's headers arrived, or the failure, for a request with
    /// no answer.
    pub time: DateTime<Utc>,
    /// The factory, millwright, the concierge or the person whose key it was.
    pub caller: String,
    /// The project a person's call counts toward. Absent for every other
    /// caller, and in lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub pool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The model server's status, or the gateway's when no server answered:
    /// 502, or 499 when the caller hung up first.
    pub status: u16,
    pub stream: bool,
    #[serde(flatten)]
    pub tokens: Tokens,
    /// When the answer ended or broke off. Absent where it is `time`, and in
    /// lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
}

impl Record {
    /// The moment the tokens were spent, for a total of use over time.
    pub fn finished(&self) -> DateTime<Utc> {
        self.ended.unwrap_or(self.time)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "usage", rename_all = "lowercase")]
pub enum Tokens {
    /// As the server reported them.
    Counted(Usage),
    /// An answer that should have said and did not, or was cut off. Not zero.
    Unknown,
    /// No answer to count: a busy answer or an error.
    None,
}

/// Append each record as a line of JSON. A record that cannot be written
/// is reported on standard error; the request it counts has already been
/// answered.
pub async fn write(path: &Path, mut records: mpsc::UnboundedReceiver<Record>) {
    let mut file = match tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
    {
        Ok(f) => f,
        Err(e) => {
            eprintln!("records: cannot open {}: {e}", path.display());
            return;
        }
    };
    while let Some(r) = records.recv().await {
        let mut line = serde_json::to_vec(&r).expect("a record serializes");
        line.push(b'\n');
        // tokio writes a file in the background: flush, or the last
        // records are lost when the gateway stops.
        if let Err(e) = async {
            file.write_all(&line).await?;
            file.flush().await
        }
        .await
        {
            eprintln!("records: cannot write {}: {e}", path.display());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Minute,
    Hour,
    Day,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    /// The minute, the hour or the day, UTC, as `span_at` names it.
    pub at: String,
    pub caller: String,
    pub pool: String,
    pub model: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub requests: u64,
    /// Requests whose usage could not be read.
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Requests with a speed: streamed, counted, with output and an end
    /// after the headers.
    pub timed: u64,
    /// The speeds of those requests added up, each its output tokens per
    /// second from the answer's headers to its end, in thousandths. Kept per
    /// request so a mean of requests can be told apart from tokens over time.
    pub rate_sum: u64,
}

impl Record {
    /// This request's output tokens per second, in thousandths, from the
    /// answer's headers to its end. Only a streamed answer has one: a whole
    /// answer's headers come with its end, so its time says nothing.
    pub fn rate(&self) -> Option<u64> {
        let Tokens::Counted(u) = self.tokens else {
            return None;
        };
        let ms = (self.ended? - self.time).num_milliseconds();
        if !self.stream || u.output == 0 || ms <= 0 {
            return None;
        }
        let ms = u64::try_from(ms).ok()?;
        Some(u.output.saturating_mul(1_000_000) / ms)
    }
}

/// The span `when` falls in, as `totals` names it: the minute
/// (`2026-10-17T13:05`), the hour (`2026-10-17T13`) or the day
/// (`2026-10-17`). The one source of the key that `Key::at` holds, so a
/// reader that picks out one span asks rather than slicing the stamp itself.
pub fn span_at(when: &DateTime<Utc>, span: Span) -> String {
    let stamp = when.to_rfc3339_opts(SecondsFormat::Secs, true);
    match span {
        Span::Minute => &stamp[..16],
        Span::Hour => &stamp[..13],
        Span::Day => &stamp[..10],
    }
    .to_owned()
}

/// Totals per minute, hour or day, caller, pool and model.
pub fn totals<'a>(
    records: impl IntoIterator<Item = &'a Record>,
    span: Span,
) -> BTreeMap<Key, Total> {
    let mut out: BTreeMap<Key, Total> = BTreeMap::new();
    for r in records {
        let at = span_at(&r.time, span);
        let t = out
            .entry(Key {
                at,
                caller: r.caller.clone(),
                pool: r.pool.clone(),
                model: r.model.clone().unwrap_or_default(),
            })
            .or_default();
        t.requests += 1;
        match r.tokens {
            Tokens::Counted(u) => {
                t.input += u.input;
                t.output += u.output;
                t.cached += u.cached.unwrap_or(0);
            }
            Tokens::Unknown => t.unknown += 1,
            Tokens::None => {}
        }
        if let Some(rate) = r.rate() {
            t.timed += 1;
            t.rate_sum = t.rate_sum.saturating_add(rate);
        }
    }
    out
}
