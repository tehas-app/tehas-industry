//! What is in flight: the gateway's open requests, counted in memory by
//! caller, pool and model, and the output tokens of the last 300 seconds, both
//! written to `live.json` beside the records for the gate to read. Counts
//! only, as in a record. [`LiveFile`] is the file as its readers take it. See `docs/specs/2026-11-03-live-token-line.md`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use tokio::time::MissedTickBehavior;

/// How often `live.json` is written.
pub const EVERY: Duration = Duration::from_secs(1);
/// How many whole seconds of tokens are kept and written.
pub const SECONDS: usize = 300;
/// The file's name, beside the records.
pub const FILE: &str = "live.json";
/// The model of a request that named none, as the totals write it.
const NO_MODEL: &str = "-";

type Key = (String, Option<String>, String, String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub caller: String,
    /// A person's project, as in a record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub pool: String,
    #[serde(default = "no_model", deserialize_with = "model_or_none")]
    pub model: String,
    pub requests: u64,
}

/// The tokens of one caller, pool and model in the last `SECONDS` whole
/// seconds, the last for `Seconds::end`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondsRow {
    pub caller: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub pool: String,
    #[serde(default = "no_model", deserialize_with = "model_or_none")]
    pub model: String,
    pub tokens: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seconds {
    /// The last whole second.
    #[serde(deserialize_with = "whole_second")]
    pub end: String,
    pub rows: Vec<SecondsRow>,
}

#[derive(Clone, Default)]
pub struct InFlight {
    /// How the records writer is doing, written beside what is in flight.
    pub records: crate::records::Watch,
    counts: Arc<Mutex<BTreeMap<Key, u64>>>,
    /// Tokens by second since the epoch, then key.
    spent: Arc<Mutex<BTreeMap<i64, BTreeMap<Key, u64>>>>,
}

/// One open request. Letting it go ends the count, so no way out of a request
/// can leave it counted, a caller hanging up included.
pub struct Open {
    live: InFlight,
    key: Key,
}

impl InFlight {
    pub fn open(
        &self,
        caller: &str,
        project: Option<&str>,
        pool: &str,
        model: Option<&str>,
    ) -> Open {
        let key = (
            caller.to_owned(),
            project.map(str::to_owned),
            pool.to_owned(),
            model.unwrap_or(NO_MODEL).to_owned(),
        );
        *self.counts().entry(key.clone()).or_default() += 1;
        Open {
            live: self.clone(),
            key,
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        self.counts()
            .iter()
            .map(|((caller, project, pool, model), requests)| Row {
                caller: caller.clone(),
                project: project.clone(),
                pool: pool.clone(),
                model: model.clone(),
                requests: *requests,
            })
            .collect()
    }

    /// The tokens of the `SECONDS` whole seconds before the one `now` is in.
    /// Older seconds are let go here.
    pub fn seconds(&self, now: DateTime<Utc>) -> Seconds {
        let end = now.timestamp() - 1;
        let first = end - SECONDS as i64 + 1;
        let mut spent = self.spent();
        spent.retain(|s, _| *s >= first);
        let mut rows: BTreeMap<&Key, Vec<u64>> = BTreeMap::new();
        for (second, keys) in spent.range(first..=end) {
            let at = usize::try_from(second - first).unwrap_or(0);
            for (key, n) in keys {
                rows.entry(key).or_insert_with(|| vec![0; SECONDS])[at] += n;
            }
        }
        Seconds {
            end: stamp(DateTime::from_timestamp(end, 0).unwrap_or(now)),
            rows: rows
                .into_iter()
                .filter(|(_, tokens)| tokens.iter().any(|n| *n > 0))
                .map(|((caller, project, pool, model), tokens)| SecondsRow {
                    caller: caller.clone(),
                    project: project.clone(),
                    pool: pool.clone(),
                    model: model.clone(),
                    tokens,
                })
                .collect(),
        }
    }

    /// Output `tokens` made from `from` to `to`, a share to each second by its part
    /// of the time. The rounding goes to the last second, so the seconds add
    /// up to `tokens`.
    fn spend(&self, key: &Key, from: DateTime<Utc>, to: DateTime<Utc>, tokens: u64) {
        if tokens == 0 {
            return;
        }
        let from = from.min(to);
        let mut spent = self.spent();
        let mut add = |second: i64, n: u64| {
            let n_at = spent
                .entry(second)
                .or_default()
                .entry(key.clone())
                .or_default();
            *n_at = n_at.saturating_add(n);
        };
        let whole = (to - from).num_milliseconds();
        let last = to.timestamp();
        if whole < 1 {
            add(last, tokens);
            return;
        }
        // A second too old to be written still takes its share, so a very
        // long answer does not pile its tokens onto its last second.
        let kept = last - SECONDS as i64;
        let mut given = 0u64;
        for second in from.timestamp()..last {
            let start = DateTime::from_timestamp(second, 0)
                .unwrap_or(from)
                .max(from);
            let stop = DateTime::from_timestamp(second + 1, 0)
                .unwrap_or(to)
                .min(to);
            let ms = (stop - start).num_milliseconds().max(0);
            let n = (u128::from(tokens) * ms as u128 / whole as u128) as u64;
            given = given.saturating_add(n);
            if n > 0 && second >= kept {
                add(second, n);
            }
        }
        add(last, tokens.saturating_sub(given));
    }

    /// The count survives a panic elsewhere: it runs in `Open`'s drop, where
    /// a second panic would take the gateway down.
    fn counts(&self) -> MutexGuard<'_, BTreeMap<Key, u64>> {
        self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spent(&self) -> MutexGuard<'_, BTreeMap<i64, BTreeMap<Key, u64>>> {
        self.spent.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Open {
    /// The answer's output `tokens`, made from `from`, its headers, to `to`,
    /// its end.
    pub fn spent(&self, from: DateTime<Utc>, to: DateTime<Utc>, tokens: u64) {
        self.live.spend(&self.key, from, to, tokens);
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let mut counts = self.live.counts();
        let Some(requests) = counts.get_mut(&self.key) else {
            return;
        };
        *requests -= 1;
        // The model is the caller's own text: a key left at zero would grow
        // the map with every name ever sent.
        if *requests == 0 {
            counts.remove(&self.key);
        }
    }
}

/// `live.json` for `records`, beside it. A records file of the name the
/// writer replaces would be lost to it, so that is refused.
pub fn path(records: &Path) -> Result<PathBuf, String> {
    let live = records.with_file_name(FILE);
    if records == live {
        return Err(format!(
            "{} is the name of the in-flight file",
            records.display()
        ));
    }
    Ok(live)
}

#[derive(Serialize)]
struct File<'a> {
    at: String,
    in_flight: &'a [Row],
    seconds: &'a Seconds,
    records: &'a crate::records::Health,
}

/// `live.json` as its readers take it. A file with a part that does not read
/// is an error as a whole, never one with less in it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LiveFile {
    pub at: DateTime<Utc>,
    pub in_flight: Vec<Row>,
    /// None in the file an older gateway left, until the new one writes
    /// after an upgrade.
    #[serde(default)]
    pub seconds: Option<Seconds>,
    /// How the gateway's records writer is doing. None as `seconds`.
    #[serde(default)]
    pub records: Option<crate::records::Health>,
}

/// The file's `text`, read.
pub fn read(text: &str) -> Result<LiveFile, serde_json::Error> {
    serde_json::from_str(text)
}

fn stamp(when: DateTime<Utc>) -> String {
    when.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn no_model() -> String {
    NO_MODEL.to_owned()
}

/// A row's model: null is none, as one left out is.
fn model_or_none<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_else(no_model))
}

/// A stamp that reads, as the file writes its own: whole seconds of UTC.
fn whole_second<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    DateTime::<Utc>::deserialize(d).map(stamp)
}

/// What `live.json` holds.
pub fn render(
    at: DateTime<Utc>,
    rows: &[Row],
    seconds: &Seconds,
    records: &crate::records::Health,
) -> String {
    serde_json::to_string(&File {
        at: stamp(at),
        in_flight: rows,
        seconds,
        records,
    })
    .expect("rows serialize")
}

/// Write `text` to a temporary file and rename it over `path`, so a reader
/// never sees half of one.
pub async fn write_once(path: &Path, text: &str) -> io::Result<()> {
    let (path, text) = (path.to_owned(), text.to_owned());
    tokio::task::spawn_blocking(move || settings::write_atomic(&path, text.as_bytes(), 0o644))
        .await
        .map_err(io::Error::other)?
}

/// Write what is in flight to `path` every `every`, for ever. This task alone
/// touches the disk, so a slow or failing one cannot reach a request.
pub async fn write(path: PathBuf, live: InFlight, every: Duration) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let now = Utc::now();
        let text = render(now, &live.rows(), &live.seconds(now), &live.records.get());
        if let Err(e) = write_once(&path, &text).await {
            eprintln!("live: cannot write {}: {e}", path.display());
        }
    }
}
