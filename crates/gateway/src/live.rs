//! What is in flight: the gateway's open requests, counted in memory by
//! caller, pool and model.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The model of a request that named none, as the totals write it.
const NO_MODEL: &str = "-";

type Key = (String, String, String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub caller: String,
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
    pub fn open(&self, caller: &str, pool: &str, model: Option<&str>) -> Open {
        let key = (
            caller.to_owned(),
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
            .map(|((caller, pool, model), requests)| Row {
                caller: caller.clone(),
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
