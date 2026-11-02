//! What is in flight: the gateway's open requests, counted in memory by
//! caller, pool and model, and written to `live.json` beside the records for
//! the gate to read. Counts only, as in a record.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use tokio::time::MissedTickBehavior;

/// How often `live.json` is written.
pub const EVERY: Duration = Duration::from_secs(5);
const FILE: &str = "live.json";
/// The model of a request that named none, as the totals write it.
const NO_MODEL: &str = "-";

type Key = (String, Option<String>, String, String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub caller: String,
    /// A person's project, as in a record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub pool: String,
    pub model: String,
    pub requests: u64,
}

#[derive(Clone, Default)]
pub struct InFlight(Arc<Mutex<BTreeMap<Key, u64>>>);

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

    /// The count survives a panic elsewhere: it runs in `Open`'s drop, where
    /// a second panic would take the gateway down.
    fn counts(&self) -> MutexGuard<'_, BTreeMap<Key, u64>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
    if records == live || records == temporary(&live) {
        return Err(format!(
            "{} is the name of the in-flight file",
            records.display()
        ));
    }
    Ok(live)
}

fn temporary(live: &Path) -> PathBuf {
    live.with_extension("json.tmp")
}

#[derive(Serialize)]
struct File<'a> {
    at: String,
    in_flight: &'a [Row],
}

/// What `live.json` holds.
pub fn render(at: DateTime<Utc>, rows: &[Row]) -> String {
    serde_json::to_string(&File {
        at: at.to_rfc3339_opts(SecondsFormat::Secs, true),
        in_flight: rows,
    })
    .expect("rows serialize")
}

/// Write `text` to a temporary file and rename it over `path`, so a reader
/// never sees half of one.
pub async fn write_once(path: &Path, text: &str) -> io::Result<()> {
    let tmp = temporary(path);
    tokio::fs::write(&tmp, text).await?;
    tokio::fs::rename(&tmp, path).await
}

/// Write what is in flight to `path` every `every`, for ever. This task alone
/// touches the disk, so a slow or failing one cannot reach a request.
pub async fn write(path: PathBuf, live: InFlight, every: Duration) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let text = render(Utc::now(), &live.rows());
        if let Err(e) = write_once(&path, &text).await {
            eprintln!("live: cannot write {}: {e}", path.display());
        }
    }
}
