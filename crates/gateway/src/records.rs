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
    /// The issue the factory's cycle or planning turn works on, from the
    /// `X-Tehas-Issue` header of the request. Kept only for a caller that is
    /// not a person, and absent with no header, with one that does not read
    /// as a number, and in lines an older gateway wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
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
    Unknown {
        /// Why the usage could not be read. Absent in lines an older gateway
        /// wrote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<Unread>,
    },
    /// No answer to count: a busy answer or an error.
    None,
}

impl Tokens {
    /// Usage unknown, for `reason`.
    pub fn unknown(reason: Unread) -> Self {
        Tokens::Unknown {
            reason: Some(reason),
        }
    }
}

/// Why a request that may have reached a model has no usage in its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unread {
    /// The caller hung up, before the answer's headers or during its body.
    Gone,
    /// A JSON answer longer than the gateway reads on the side for usage.
    /// The caller still got all of it.
    TooBig,
    /// The whole answer came and said no usage.
    NoUsage,
    /// The model server's answer broke off with an error.
    Broken,
}

/// The size past which the records file is rotated. The readers of the raw
/// file stream it, and the gate follows a rotation by the file's inode, so
/// this bounds one file, not what is kept.
pub const ROTATE_BYTES: u64 = 64 * 1024 * 1024;

/// Append each record as a line of JSON to `path`. Before a line would take
/// the file past `max`, the file is renamed by `rotated_name` and a new one
/// is started, so a line is never split between two files.
///
/// A record that cannot be written is reported on standard error; the request
/// it counts has already been answered. A failed write reopens the file once
/// and tries again. A failure is said once, not once per request, and the
/// first write that works again says so.
pub async fn write(path: &Path, max: u64, records: mpsc::UnboundedReceiver<Record>) {
    write_saying(
        path,
        max,
        records,
        |what| eprintln!("records: {what}"),
        || {},
    )
    .await;
}

/// `write`, saying what goes wrong and right through `say`, and calling
/// `handled` once each record is written or given up on. A test waits on
/// `handled` to know the writer has caught up, rather than on a clock.
pub async fn write_saying(
    path: &Path,
    max: u64,
    mut records: mpsc::UnboundedReceiver<Record>,
    say: impl FnMut(&str),
    mut handled: impl FnMut(),
) {
    let mut out = Out {
        path,
        file: None,
        size: 0,
        failing: None,
        say,
    };
    out.reopen().await;
    while let Some(r) = records.recv().await {
        let mut line = serde_json::to_vec(&r).expect("a record serializes");
        line.push(b'\n');
        if out.size > 0 && out.size.saturating_add(line.len() as u64) > max {
            out.rotate().await;
        }
        let mut done = out.append(&line).await;
        if done.is_err() {
            out.reopen().await;
            done = out.append(&line).await;
        }
        match done {
            Ok(()) => {
                out.size = out.size.saturating_add(line.len() as u64);
                if out.failing.take().is_some() {
                    (out.say)(&format!("writing {} again", path.display()));
                }
            }
            Err(e) => out.fail(&format!("cannot write {}: {e}", path.display())),
        }
        handled();
    }
}

/// The records file being written, and whether its last failure was said.
struct Out<'a, S: FnMut(&str)> {
    path: &'a Path,
    file: Option<tokio::fs::File>,
    /// The file's size as this writer knows it: what it found plus what it
    /// wrote.
    size: u64,
    /// The failure said last, until a write works again.
    failing: Option<String>,
    say: S,
}

impl<S: FnMut(&str)> Out<'_, S> {
    async fn reopen(&mut self) {
        let opened = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path)
            .await;
        match opened {
            Ok(f) => {
                self.size = f.metadata().await.map_or(0, |m| m.len());
                self.file = Some(f);
            }
            Err(e) => {
                self.file = None;
                self.fail(&format!("cannot open {}: {e}", self.path.display()));
            }
        }
    }

    async fn append(&mut self, line: &[u8]) -> std::io::Result<()> {
        let Some(file) = self.file.as_mut() else {
            return Err(std::io::Error::other("not open"));
        };
        file.write_all(line).await?;
        // tokio writes a file in the background: flush, or the last records
        // are lost when the gateway stops.
        file.flush().await
    }

    /// Rename the file and start a new one. A rename that fails keeps the
    /// file growing rather than losing a record.
    async fn rotate(&mut self) {
        if let Some(mut f) = self.file.take() {
            let _ = f.flush().await;
        }
        let to = rotated_name(self.path, Utc::now());
        if let Err(e) = tokio::fs::rename(self.path, &to).await {
            self.fail(&format!(
                "cannot rotate {} to {}: {e}",
                self.path.display(),
                to.display()
            ));
        }
        self.reopen().await;
    }

    fn fail(&mut self, what: &str) {
        if self.failing.is_none() {
            (self.say)(what);
            self.failing = Some(what.to_owned());
        }
    }
}

/// Where a rotated file goes: `records-20261103T120007.123Z.jsonl` beside
/// `records.jsonl`. The stamp is when it was rotated, so names sort by age
/// and a reader can tell which files may hold a given day. A name that is
/// taken moves on a millisecond, which keeps that order.
pub fn rotated_name(path: &Path, at: DateTime<Utc>) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .map_or("records".into(), |s| s.to_string_lossy());
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut at = at;
    loop {
        let to = dir.join(format!("{stem}-{}.jsonl", at.format("%Y%m%dT%H%M%S%.3fZ")));
        if !to.exists() {
            return to;
        }
        at += chrono::TimeDelta::milliseconds(1);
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
            Tokens::Unknown { .. } => t.unknown += 1,
            Tokens::None => {}
        }
        if let Some(rate) = r.rate() {
            t.timed += 1;
            t.rate_sum = t.rate_sum.saturating_add(rate);
        }
    }
    out
}
